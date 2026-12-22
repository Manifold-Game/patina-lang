//! Lowering a typed body to PIR.
//!
//! A handler or function becomes one function: `Counter.use(ctx, self_handle, self_id,
//! params…)`. `ctx` points at the run's frame table: one `i32` per unit of the mod,
//! the address of that unit's state frame ([`crate::frame`]) on the run's entity,
//! filled by the host backend for the units the run can reach. `self_handle` and
//! `self_id` are the entity the run is about; the values follow, flattened. A call to a
//! function of the mod (`hinge.toggle()`) passes the same table and entity, so sibling
//! units share one run. Statements start with a [`Inst::Pos`], so the line table
//! has a row for each. Integer arithmetic that overflows faults (decisions, "Types and
//! values": the run fails, the same way in dev and release); `div` and `%` round down
//! [B8] and fault on a zero divisor, saying so before they trap. Floats and quantities
//! are `f64`s in their canonical unit.
//!
//! Data segments and fault sites are numbered within the function; the module that
//! takes the function renumbers them ([`Lowered`]), so a function lowered once is
//! reused in any module.

use std::collections::BTreeMap;

use patina_host::surface::ContextEntries;
use patina_host::types::{Kept, Slot as LayoutSlot};
use patina_sema::thir::{
    BinOp as TB, BodyKind, ConservedUse, Expr as TE, ExprKind as TK, InterpPart, ListEdit, ListFn,
    LocalId, MapAll, MapOp, Pat, Place, QueryOf, RangeKind, RoundMode, Stmt, StrOp, Trigger,
    UnOp as TU, WaitKind,
};
use patina_sema::{Repr, Ty, TypedBody};
use patina_syntax::{LineIndex, TextRange};

use crate::frame::{FrameLayout, Slot, Stored, stored};
use crate::suspend::{self, Analysis, Hidden, Live};
use crate::{
    BinOp, Callee, ConservedOp, DataId, Expr, Function, HostOp, Imm, Inst, Local, MemTy, Operand,
    SrcPos, UnOp, ValTy, host_ops,
};

/// A lowered function with its own data segments and fault sites.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lowered {
    pub function: Function,
    /// Data segments, by the `DataId`s the function uses.
    pub data: Vec<Vec<u8>>,
    /// Fault sites, by the site numbers the function uses.
    pub sites: Vec<SrcPos>,
    /// The body's cost label: its name and where it is declared.
    pub label: (String, SrcPos),
    /// A function that waits: its wait sites, for the declarations [M4].
    pub sites_wait: Vec<WaitSite>,
    /// The text the body makes for each reader: each template's key, its words in
    /// the catalog's syntax and the line they are written on, for the mod's
    /// catalog [C11; screens-text-1].
    pub texts: Vec<(String, String, u32)>,
}

/// A wait site of a resumable function, as the engine is told it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WaitSite {
    pub function: u32,
    pub site: u32,
    pub layout: u64,
    /// What the site says (`wait 2s`, or [`suspend::START_SITE`]): its id is made
    /// from it, and two sites of one id are told apart by it (P0817).
    pub name: String,
    /// The function's name (`Hoard.fill`): the engine names a resumed task by it.
    pub function_name: String,
    pub line: u32,
}

/// The mod's and the host's names, by the numbers types carry: what lowering needs
/// to spell a type out (a wait's layout, [`crate::suspend`]) and to give an enum
/// case's name. Hashable, so a cache of lowered bodies can key on it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Names {
    /// Each enum's name and its cases' names, by enum id.
    pub enums: Vec<(String, Vec<String>)>,
    /// The host type a tool's code reads as a value and its type (the profile's
    /// `lowering.tool.value`; Manifold's `Block` in a brush's code) [rung 16].
    pub tool_value: Option<Ty>,
    /// The host type a tool's code reads as its number in the stroke (the profile's
    /// `lowering.tool.index`; Manifold's `Blueprint`) [rung 16].
    pub tool_index: Option<Ty>,
    /// The backend's entries a tool's code calls for a value it names and for a
    /// draw (the profile's `lowering.tool.named` and `.random`) [rung 16; E2, E3].
    pub tool_named: Option<String>,
    pub tool_random: Option<String>,
    /// The host's types, by id.
    pub host_types: Vec<String>,
    /// The host's enum of areas (the profile's `types.roles.area`; Manifold's
    /// `Area`): two are the same when they hold the same cells.
    pub area: Option<Ty>,
    /// The mod's units (and other holders of functions), by index.
    pub units: Vec<String>,
    /// The mod's amount types, by index.
    pub conserved: Vec<String>,
    /// Traits, by index.
    pub traits: Vec<String>,
    /// The host's functions that can fail, and what with [A1]: their status comes
    /// first among what they give.
    pub fails: Vec<(patina_host::BindingId, Ty)>,
    /// Each unit's vars' names, by unit and var: a map entry's cell is
    /// named after its var (`listings/7`) [A5].
    pub vars: Vec<Vec<String>>,
    /// The host's context blocks whose code runs between two entries of the
    /// backend's, by their word (the profile's `contexts`, [`ContextEntries`]).
    pub contexts: BTreeMap<String, ContextEntries>,
    /// The host's members the compiled code works out itself (the profile's
    /// `inline` members): a place's parts and steps, a random offset, an area's
    /// cells, and what is carried as nothing [B6].
    pub pure: Vec<(patina_host::BindingId, Pure)>,
    /// The jobs a script waits for (the profile's `job` members), each with the
    /// backend's glue that starts it [B6; world-fill; TIER-2 A6].
    pub edits: Vec<(patina_host::BindingId, JobStart)>,
    /// A var of the mod can keep a player: one read from it is their id until
    /// their body is needed [A5]. A mod with none has no code for it.
    pub keeps_players: bool,
    /// The backend's entry a match on a carrier calls to narrow it to the host's
    /// narrowed handle (the profile's `types.narrow`): given the carrier's handle,
    /// `(found, three values)`. `None` for a host with no narrowed handle, whose
    /// carriers never narrow.
    pub narrow: Option<String>,
    /// The mod's things are wide ([`wide_things`]): it keeps one past the tick,
    /// or its own blocks offer a trait it searches [X3, E7].
    pub wide_things: bool,
    /// The functions (qualified) whose guard, called on another entity, reads the
    /// caller's frame table: their code reaches further, but only to some of the
    /// mod's units (`patina_sema::access::Access::guard_reads_frames`).
    pub framed_guards: std::collections::BTreeSet<String>,
    /// The mod's own functions (qualified) that answer from a task of their own
    /// (`patina_sema::waiting::answers_from_task`): a waiting call of one on another
    /// entity starts that task in the module and waits on its key [M3;
    /// patina-1.0.md 166], where a dependency's goes through the host.
    pub answered_in_task: std::collections::BTreeSet<String>,
    /// The host's members that only read (the host admits them in `read` mode
    /// [H3]): a call of one does nothing a failed call's nested run must undo.
    pub reads: std::collections::BTreeSet<patina_host::BindingId>,
    /// By trait: the mod's own structs that offer it (name and type), what a data
    /// record's trait field may hold, and the trait's functions' names [Q2].
    pub trait_offers: Vec<Vec<(String, Ty)>>,
    pub trait_fns: Vec<Vec<String>>,
    /// The frames of the units client code reads, by unit: those it needs
    /// in the run's frame table [P6; rung 14], and any other on another entity, in
    /// the frame its part is read into [D3]. Every unit's, in a mod with
    /// client code.
    pub need_layouts: BTreeMap<u16, crate::frame::FrameLayout>,
    /// Whether any unit keeps a map in a var: the frames are shared before they are
    /// saved ([`crate::SHARE_FRAMES`]).
    pub map_vars: bool,
    /// Of those units' vars, the ones only the entity's owner's machine has
    /// (`sync(owner)`), by unit and var: a read asks first whether this
    /// machine has them ([`crate::OWNERS_PART`]).
    pub need_owners: std::collections::BTreeSet<(u16, usize)>,
    /// The members with anchored arguments (the profile's `anchors`: Manifold's
    /// drawing calls), each with the arguments that are a shape's ends (places it
    /// may anchor at a socket), and the member a call of which in such an argument
    /// is an anchor (the profile's `anchor`: Manifold's model socket) [P6; rung 14].
    pub draw_points: Vec<(patina_host::BindingId, Vec<usize>)>,
    pub socket: Option<patina_host::BindingId>,
    /// The calls whose refusal by the host ends the run with the host's reason in
    /// the script log, as a fault does (the profile's `sited` members): each is
    /// handed, after its arguments, its site and the run's entity, for the
    /// problem's line and subject [tier 1].
    pub sited: Vec<patina_host::BindingId>,
    /// The members handed the run's entity after their arguments (the profile's
    /// `carrier` members: Manifold's `world` and `realm`), so the backend knows
    /// whose they are, the code's entity's [O8; reach].
    pub here: Vec<patina_host::BindingId>,
    /// The members with an argument that names a setting (the profile's
    /// `setting_arg`: Manifold's handle `drag`), and its place among their
    /// arguments: the setting is passed as its index, not its value [E5; rung 18].
    pub drag: Vec<(patina_host::BindingId, usize)>,
    /// Where each unit's vars and settings are kept, when the host wakes a
    /// paused call on a change to one (`task_watch_same_tick`) [I5]: by
    /// unit, the engine's type id of each var's part and of the settings
    /// part. Told by the host's backend; empty when it doesn't, and then every
    /// `wait until` is checked each tick, as before.
    pub watch_parts: BTreeMap<String, WatchParts>,
    /// Code of the mod waits for an event [I4c]: a race that resolves drops the
    /// events its calls paused on ([`task_rt::EVENTS_CLEAR`]). Told by whoever
    /// knows the bodies; a mod with none has the code it always had.
    pub event_waits: bool,
    /// The host's asset types whose settings the backend keeps as their dense ids
    /// until code reads them: a read of one first calls [`crate::ASSET_SETTING`]
    /// (criterion 4's C05). Empty: every setting is read as it is kept.
    pub kept_assets: std::collections::BTreeSet<u16>,
    /// How the host makes `text`, when it translates text for each reader: a text
    /// value is then the host's message, a key and its arguments [C11;
    /// screens-text-1]. `None`: text is its words, as a string is.
    pub text: Option<crate::text::TextForm>,
    /// Each unit's settings' names, and each host member's name by its binding:
    /// what a value in text is named by in the catalog [C11; screens-text-1].
    pub settings: Vec<Vec<String>>,
    pub member_names: BTreeMap<patina_host::BindingId, String>,
    /// The host backend's code for its nodes lowered in place
    /// ([`patina_sema::thir::NodeLowering::Inline`]; [`crate::inline`]). None for a
    /// backend that has no such nodes: one met traps.
    pub inline: crate::inline::HostInline,
}

/// Where one unit's state is kept ([`Names::watch_parts`]) [I5].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct WatchParts {
    /// Each var's part, by var; `None` for one that can't be watched.
    pub vars: Vec<Option<u64>>,
    /// The settings part, when the unit has settings.
    pub settings: Option<u64>,
}

/// A member of the host's the compiled code works out itself ([`Names::pure`]): what
/// the host's profile declares it is (`lowering.members.<target>.inline`).
pub use patina_host::lowering::Inline as Pure;

/// A job a script waits for ([`Names::edits`]): the backend's glue that starts it,
/// and whether that glue takes the call's receiver before its arguments.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JobStart {
    pub glue: String,
    pub receiver: bool,
    /// The glue that reads the job's end from the event that woke the call
    /// (`lowering.members.<target>.done`).
    pub done: String,
    /// The host event the job's end wakes the call with (`<Type>.<event>`).
    pub event: String,
}

/// The most cells an area's `cells` lists: as many as a fill takes [B6; areas].
pub const AREA_CELLS: i64 = 32_768;
/// `Area`'s cases after `box` (0), in the prelude's order [TIER-2 A6].
pub const AREA_SPHERE: i32 = 1;
pub const AREA_COLUMN: i32 = 2;
/// Where each case's values start in an `Area`'s flat values: a box's corners, a
/// sphere's centre then radius, a column's base then radius and height.
pub const AREA_AT: [usize; 3] = [1, 7, 11];
/// The most a sphere's or a column's radius, or a column's height, is taken as: past
/// any world, and small enough that a square of an offset within one can't wrap.
pub const AREA_REACH: i64 = 1 << 30;

/// Whether a value of type `ty` holds a player.
fn holds_player(ty: Ty) -> bool {
    match ty {
        t if t.is_narrowed() => true,
        Ty::Opt(t) => holds_player(*t),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_player(*t)),
        Ty::Map(kv) => holds_player(kv.0) || holds_player(kv.1),
        Ty::List(t) => holds_player(*t),
        _ => false,
    }
}

impl Names {
    pub fn of(
        prelude: &patina_sema::HostPrelude,
        units: &[patina_sema::UnitSig],
        conserved: &[String],
    ) -> Names {
        // What the host's profile says lowering does for its members beyond a call.
        let lowering = &prelude.surface.lowering;
        let lowered = || {
            prelude.all_members().filter_map(|m| {
                let l = lowering.member(m.target.as_deref()?)?;
                Some((m, l))
            })
        };
        Names {
            enums: prelude
                .enums
                .iter()
                .map(|e| (e.name.clone(), e.cases.clone()))
                .collect(),
            tool_value: lowering
                .tool
                .value
                .as_deref()
                .and_then(|n| prelude.host_ty(n)),
            tool_index: lowering
                .tool
                .index
                .as_deref()
                .and_then(|n| prelude.host_ty(n)),
            tool_named: lowering.tool.named.clone(),
            tool_random: lowering.tool.random.clone(),
            host_types: prelude.types.iter().map(|t| t.name.clone()).collect(),
            area: prelude.role_ty(patina_host::roles::TypeRole::Area),
            units: units.iter().map(|c| c.name.clone()).collect(),
            conserved: conserved.to_vec(),
            traits: prelude.traits.iter().map(|t| t.name.clone()).collect(),
            fails: prelude
                .members
                .iter()
                .chain(&prelude.globals)
                .filter_map(|m| Some((m.id, m.fails?)))
                .collect(),
            vars: units
                .iter()
                .map(|c| c.vars.iter().map(|v| v.name.clone()).collect())
                .collect(),
            contexts: prelude
                .surface
                .contexts
                .iter()
                .filter_map(|(w, c)| Some((w.clone(), c.entries.clone()?)))
                .collect(),
            pure: lowered()
                .filter_map(|(m, l)| Some((m.id, l.inline?)))
                .collect(),
            edits: lowered()
                .filter_map(|(m, l)| {
                    let glue = l.job.clone()?;
                    let receiver = l.job_receiver;
                    let (done, event) = (l.job_done.clone()?, l.job_event.clone()?);
                    Some((
                        m.id,
                        JobStart {
                            glue,
                            receiver,
                            done,
                            event,
                        },
                    ))
                })
                .collect(),
            narrow: prelude.surface.types.narrow.clone(),
            keeps_players: units
                .iter()
                .any(|c| c.vars.iter().any(|v| holds_player(v.ty))),
            // Told by whoever knows what each function reaches: none, until then.
            framed_guards: Default::default(),
            answered_in_task: units
                .iter()
                .flat_map(|c| {
                    c.fns
                        .iter()
                        .filter(|f| patina_sema::waiting::answers_from_task(c, f))
                        .map(|f| f.qualified.clone())
                })
                .collect(),
            wide_things: false,
            inline: crate::inline::HostInline::default(),
            reads: prelude
                .all_members()
                .filter(|m| m.reads)
                .map(|m| m.id)
                .collect(),
            trait_offers: (0..prelude.traits.len() as u16)
                .map(|t| trait_offers(prelude, t))
                .collect(),
            trait_fns: prelude
                .traits
                .iter()
                .map(|t| t.fns.iter().map(|f| f.name.clone()).collect())
                .collect(),
            draw_points: lowered()
                .filter(|(_, l)| !l.anchors.is_empty())
                .map(|(m, l)| (m.id, l.anchors.clone()))
                .collect(),
            socket: lowered().find(|(_, l)| l.anchor).map(|(m, _)| m.id),
            sited: lowered()
                .filter(|(_, l)| l.sited)
                .map(|(m, _)| m.id)
                .collect(),
            here: lowered()
                .filter(|(_, l)| l.carrier)
                .map(|(m, _)| m.id)
                .collect(),
            drag: lowered()
                .filter_map(|(m, l)| {
                    let label = l.setting_arg.as_deref()?;
                    Some((m.id, m.params.iter().position(|p| p.name == label)?))
                })
                .collect(),
            // Told by the host's backend when the host can wake a paused call on a
            // change: none, until then.
            watch_parts: Default::default(),
            // Told by whoever knows the bodies: none, until then.
            event_waits: false,
            kept_assets: Default::default(),
            // Told by the host's backend: none, until then.
            text: None,
            settings: units
                .iter()
                .map(|c| c.settings.iter().map(|s| s.name.clone()).collect())
                .collect(),
            member_names: prelude
                .all_members()
                .map(|m| (m.id, m.name.clone()))
                .collect(),
            map_vars: units
                .iter()
                .any(|c| c.vars.iter().any(|v| matches!(v.ty, Ty::Map(_)))),
            need_layouts: if units.iter().any(|c| c.local_side.is_some()) {
                units
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.is_attached() && c.local_side.is_none())
                    .map(|(i, c)| (i as u16, crate::frame::layout(c)))
                    .collect()
            } else {
                BTreeMap::new()
            },
            need_owners: (0..units.len())
                .filter(|_| units.iter().any(|c| c.local_side.is_some()))
                .flat_map(|i| {
                    units[i]
                        .vars
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| v.audience == patina_sema::Audience::Owner)
                        .map(move |(k, _)| (i as u16, k))
                })
                .collect(),
        }
    }

    /// What the compiled code works out itself of `binding`, if it does.
    pub fn pure_of(&self, binding: patina_host::BindingId) -> Option<Pure> {
        self.pure
            .iter()
            .find(|(b, _)| *b == binding)
            .map(|(_, p)| *p)
    }

    /// What host function `binding` fails with, when it can.
    pub fn fails_of(&self, binding: patina_host::BindingId) -> Option<Ty> {
        self.fails
            .iter()
            .find(|(b, _)| *b == binding)
            .map(|(_, t)| *t)
    }
}

/// The machine value of one slot of a host's flat layout.
fn val_ty(slot: LayoutSlot) -> ValTy {
    match slot {
        LayoutSlot::I32 => ValTy::I32,
        LayoutSlot::I64 => ValTy::I64,
        LayoutSlot::F64 => ValTy::F64,
    }
}

/// The machine values a language type is flattened into.
pub fn flat(ty: Ty) -> Vec<ValTy> {
    match ty {
        // A moment is milliseconds since 1970, UTC [A8].
        Ty::Int | Ty::Moment => vec![ValTy::I64],
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Squared(_) => vec![ValTy::F64],
        Ty::Bool | Ty::Enum(_) => vec![ValTy::I32],
        // A block read as a type: the cell's value [B6; blocks-1].
        Ty::Keyed(_) => vec![ValTy::I32],
        // A block a query found: its type's offer id, then its cell as a wide
        // thing's lasting form holds it (its world's two halves, x and y in one
        // value, z and the case in the last) [X5].
        Ty::FoundHandle => vec![ValTy::I64; 5],
        // A struct is its fields in order [A4].
        Ty::Struct(s) => s.fields.iter().flat_map(|(_, t)| flat(*t)).collect(),
        // An enum whose cases carry values: its case, then every case's values.
        Ty::Payload(p) => {
            let mut v = vec![ValTy::I32];
            for (_, fields) in &p.cases {
                for (_, t) in fields {
                    v.extend(flat(*t));
                }
            }
            v
        }
        Ty::Str | Ty::Text => vec![ValTy::I32, ValTy::I32],
        Ty::Host(h) => match h.repr {
            // A handle's layout is its role's, which the core defines, as it does
            // the task runtime's that keeps one across a wait: the carrier is its
            // handle and its lasting id; the narrowed carrier is where it is
            // connected, its lasting id high and low, and its carrier's handle and
            // lasting id. A host names the types and their roles, not the layouts.
            Repr::Carrier(_) => vec![ValTy::I64, ValTy::I64],
            Repr::Narrowed(_) => vec![ValTy::I64; 5],
            // A time of day: whole seconds from midnight.
            Repr::Clock(_) => vec![ValTy::I64],
            // The host's own layout, slot by slot.
            Repr::Flat(l) => l.slots.iter().map(|s| val_ty(*s)).collect(),
            Repr::Asset => vec![ValTy::I32, ValTy::I32],
            Repr::Entity => vec![ValTy::I64, ValTy::I64],
            Repr::EntityName => vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            Repr::Unit => vec![],
            Repr::Placed => vec![ValTy::I64],
            // What the host named it by [tags-and-cues].
            Repr::Handle => vec![ValTy::I64],
        },
        Ty::Remote(_) => vec![ValTy::I64, ValTy::I64],
        Ty::Conserved(_) => vec![ValTy::I32],
        // A task by its id; `none` is 0 (ids are never 0) [M3].
        Ty::Task => vec![ValTy::I64],
        // A `T?` whose `T` has a value it never takes is carried as a `T`; any
        // other says whether it is there first [F1].
        Ty::Opt(t) if t.has_niche() => flat(*t),
        Ty::Opt(t) => {
            let mut v = vec![ValTy::I32];
            v.extend(flat(*t));
            v
        }
        // A value passed where a trait is wanted: its type's name, then its bytes.
        Ty::Trait(_) => vec![ValTy::I32; 4],
        // A thing: its entity (handle and lasting id) and the type id of the
        // unit on it that offers the trait [X3]. In a mod whose things are
        // wide: its handle, its offer and its lasting form ([`wide_things`]).
        Ty::Thing(_) if wide_things() => vec![ValTy::I64; 6],
        Ty::Thing(_) => vec![ValTy::I64; 3],
        // A list: where its items are in this run's memory, and how many. A map
        // likewise, where its entries are.
        Ty::List(_) | Ty::Map(_) => vec![ValTy::I32, ValTy::I32],
        // A range of ints: its first, its last and its step, both ends in and the
        // step below zero when it counts down; of a float or quantity: its low
        // end, its high end and whether the high end is in [T4].
        Ty::Range(of) if *of == Ty::Int => vec![ValTy::I64; 3],
        Ty::Range(_) => vec![ValTy::F64, ValTy::F64, ValTy::I32],
        Ty::Needed(_) | Ty::Unit | Ty::Error | Ty::None => vec![],
    }
}

/// Where field `index` of a struct (or a place's coordinate) starts among its flat
/// values, and how many it has.
pub fn field_span(ty: Ty, index: usize) -> (usize, usize) {
    match ty {
        Ty::Struct(s) => {
            let start = s.fields[..index].iter().map(|(_, t)| flat(*t).len()).sum();
            (start, flat(s.fields[index].1).len())
        }
        _ => (index, 1),
    }
}

/// Where case `case`'s values start among an enum's flat values (after its case
/// number), and how many there are.
pub fn case_span(ty: Ty, case: usize) -> (usize, usize) {
    let Ty::Payload(p) = ty else { return (1, 0) };
    let width = |c: usize| -> usize { p.cases[c].1.iter().map(|(_, t)| flat(*t).len()).sum() };
    let start = 1 + (0..case).map(width).sum::<usize>();
    (start, width(case))
}

/// What a `match` over a `T?` chooses when it is none: no case, status or player
/// is ever this [dec:235].
const NONE_ARM: i32 = -100;

/// What a `match`'s arms take their values from: the enum whose cases they name,
/// a success's or a player's values, a case's values, and the whole value matched
/// on (for [`Pat::Bind`]) [C18].
type ArmValues = (Ty, Vec<Operand>, Vec<Operand>, Vec<Operand>);

/// A missing value of optional type `T?`: a task id of 0, an enum case of -1,
/// and for any other `T`, "not there" and zeros.
pub fn none_of(ty: Ty) -> Vec<Operand> {
    match ty.inner().unwrap_or(ty) {
        Ty::Task => vec![Operand::I64(0)],
        Ty::Enum(_) => vec![Operand::I32(-1)],
        Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle) => vec![Operand::I64(0)],
        other if other.has_niche() => flat(other).into_iter().map(zero_of).collect(),
        other => {
            let mut v = vec![Operand::I32(0)];
            v.extend(flat(other).into_iter().map(zero_of));
            v
        }
    }
}

/// `patina.has.<Component>(handle) -> bool`: whether an entity carries one of the
/// mod's units (an `if let … with` narrows by it) [F2].
pub fn has_unit_entry(unit: &str) -> String {
    format!("patina.has.{unit}")
}

/// What a function gives back, flattened: a function that can fail gives its
/// status first (-1 for success, else its error's case) [A1], then its success,
/// then the values its error's cases carry, when they carry some [A3].
pub fn flat_result(ret: Ty, fails: Option<Ty>) -> Vec<ValTy> {
    let mut out = Vec::new();
    if fails.is_some() {
        out.push(ValTy::I32);
    }
    out.extend(flat(ret));
    out.extend(fail_flat(fails));
    out
}

/// The values a failure carries, after a failing function's success: every case's,
/// as an enum with values lays them out after its case [A3]. None for a plain
/// enum, so a function that fails with one is what it always was.
pub fn fail_flat(fails: Option<Ty>) -> Vec<ValTy> {
    match fails {
        Some(t @ Ty::Payload(_)) => flat(t).split_off(1),
        _ => Vec::new(),
    }
}

/// From one item of a list of `item`s to the next: an entity's or a thing's row
/// is as wide as the host's answer gives it ([`crate::ENTITY_BYTES`]); any other
/// item is its flat values side by side, eight bytes each.
pub fn list_stride(item: Ty) -> u32 {
    match item {
        Ty::Thing(_) if wide_things() => crate::WIDE_THING_BYTES,
        t if t.is_carrier() || matches!(t, Ty::Thing(_)) => crate::ENTITY_BYTES,
        other => 8 * flat(other).len() as u32,
    }
}

/// From one row of a map of `key`s to `value`s to the next: the key's flat values,
/// then the value's, eight bytes each ([`crate::maps`]).
pub fn map_stride(key: Ty, value: Ty) -> u32 {
    key_width(key) + 8 * flat(value).len() as u32
}

/// Where a map row's value starts: after its key's flat values (an int's one, a
/// string's two, a player's five) [A5; rung 13].
pub fn key_width(key: Ty) -> u32 {
    8 * flat(key).len() as u32
}

/// How a flat value is kept in an eight-byte cell of memory, and the value it
/// reads back as.
/// The mod's own structs offering trait `t`, in the order a trait value's offer
/// counts them ([`crate::DATA_OFFER`]): the lowering's dispatch and the backend's
/// decode of a trait value agree on it.
pub fn trait_offers(prelude: &patina_sema::HostPrelude, t: u16) -> Vec<(String, Ty)> {
    prelude
        .structs
        .iter()
        .filter(|s| !s.file.is_empty() && !prelude.is_foreign(&s.name))
        .filter(|s| s.traits.contains(&t))
        .map(|s| (s.name.clone(), s.ty))
        .collect()
}

fn cell_of(t: ValTy) -> (MemTy, ValTy) {
    match t {
        ValTy::I32 => (MemTy::I32, ValTy::I32),
        ValTy::I64 => (MemTy::I64, ValTy::I64),
        _ => (MemTy::F64, ValTy::F64),
    }
}

/// Where each unique part of a map's value is among its flat values, its type, and
/// the field it is when the value is a struct [A5, A6]. A struct's unique fields
/// are each a part of their own (lang-core-4); a unique struct of plain values has
/// none, the checker alone conserving it.
fn unique_parts(ty: Ty) -> Vec<(usize, Ty, Option<String>)> {
    match ty {
        Ty::Struct(s) => {
            let mut parts = Vec::new();
            let mut at = 0;
            for (name, t) in &s.fields {
                for (o, leaf, _) in unique_parts(*t) {
                    parts.push((at + o, leaf, Some(name.clone())));
                }
                at += flat(*t).len();
            }
            parts
        }
        t if t.is_unique() => vec![(0, t, None)],
        _ => Vec::new(),
    }
}

/// `n / d` rounded down (`d` not 0).
fn floor_div(n: i128, d: i128) -> i128 {
    let q = n / d;
    if n % d != 0 && ((n < 0) != (d < 0)) {
        q - 1
    } else {
        q
    }
}

/// `n / d` rounded up (`d` not 0).
fn ceil_div(n: i128, d: i128) -> i128 {
    -floor_div(-n, d)
}

/// A `T?` that is there, from `T`'s values.
fn some_of(inner: Ty, vals: Vec<Operand>) -> Vec<Operand> {
    // `T??` is `T?` ([`Ty::opt`]): an item of a `[int?]` that is there already says
    // whether it holds a value.
    if inner.has_niche() || matches!(inner, Ty::Opt(_)) {
        return vals;
    }
    let mut v = vec![Operand::I32(1)];
    v.extend(vals);
    v
}

fn zero_of(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => Operand::I32(0),
        ValTy::I64 => Operand::I64(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

/// The bit that tells a look at an amount in a map from a held value's handle: a
/// host's ledger gives handles from 1, and a run's memory ends at two gigabytes.
const LOOK: i32 = i32::MIN;

/// The parameters every handler and function takes before its own: the frame table,
/// the entity's handle and its durable id.
pub const HANDLER_PREFIX: [ValTy; 3] = [ValTy::I32, ValTy::I64, ValTy::I64];

/// The frame table's slot for unit `index`.
pub fn ctx_offset(index: u16) -> u32 {
    u32::from(index) * 4
}

/// Lower a body of the unit whose frame is `layout`.
pub fn lower_handler(
    body: &TypedBody,
    layout: &FrameLayout,
    index: &LineIndex,
    file: u32,
) -> Lowered {
    lower_body(body, layout, index, file, false, &Names::default())
}

/// Lower a body; `resumable` for a function that waits (module docs of
/// [`crate::suspend`]).
/// `patina.upgrade.mark(var)`: an upgrade set unit var `var` [O5].
pub const UPGRADE_MARK: &str = "patina.upgrade.mark";

/// `patina.upgrade.old.<Unit>.<name>() -> (there, value…)`: an older copy's
/// var [O5].
pub fn upgrade_old(unit: &str, name: &str) -> String {
    format!("patina.upgrade.old.{unit}.{name}")
}

thread_local! {
    static WIDE_THINGS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the things of the mod being built are wide: 48 bytes (handle, offer,
/// and the lasting form: an entity's id or a cell), not 24 (handle, lasting id,
/// unit). A mod's things are wide when it can need a block's lasting form:
/// it keeps one past the tick, or its own blocks offer a trait it searches
/// [X3, E7]. Set for the mod by [`with_thing_width`].
pub fn wide_things() -> bool {
    WIDE_THINGS.with(|w| w.get())
}

/// `f`, with the things of the mod being built `wide` or not.
pub fn with_thing_width<R>(wide: bool, f: impl FnOnce() -> R) -> R {
    let before = WIDE_THINGS.with(|w| w.replace(wide));
    let out = f();
    WIDE_THINGS.with(|w| w.set(before));
    out
}

pub fn lower_body(
    body: &TypedBody,
    layout: &FrameLayout,
    index: &LineIndex,
    file: u32,
    resumable: bool,
    names: &Names,
) -> Lowered {
    with_thing_width(names.wide_things, || {
        lower_body_in(body, layout, index, file, resumable, names)
    })
}

fn lower_body_in(
    body: &TypedBody,
    layout: &FrameLayout,
    index: &LineIndex,
    file: u32,
    resumable: bool,
    names: &Names,
) -> Lowered {
    let mut params: Vec<ValTy> = HANDLER_PREFIX.to_vec();
    for p in &body.params {
        params.extend(flat(body.local(*p).ty));
    }
    let mut results = flat_result(body.ret, body.fails);
    if resumable {
        params.push(ValTy::I32);
        results.insert(0, ValTy::I32);
    }
    let mut f = Function::new(body.qualified.clone(), params, results);
    let pos = |r: TextRange| {
        let lc = index.line_col(r.start);
        SrcPos {
            file,
            line: lc.line,
            col: lc.col,
        }
    };
    f.decl = Some(pos(body.header));
    // THIR locals to PIR slots: parameters take the function's parameters.
    let mut slots: Vec<Vec<Local>> = vec![Vec::new(); body.locals.len()];
    let mut next = HANDLER_PREFIX.len() as u32;
    for p in &body.params {
        let n = flat(body.local(*p).ty).len() as u32;
        slots[p.0 as usize] = (next..next + n).map(Local).collect();
        next += n;
    }
    let mode = resumable.then_some(Local(next));
    // Every local has its slots from the start: a resumed call fills them before
    // the statements that declared them, which it skips.
    for (i, l) in body.locals.iter().enumerate() {
        if slots[i].is_empty() {
            slots[i] = flat(l.ty).into_iter().map(|t| f.local(t)).collect();
        }
    }
    // The unit's own frame, from the run's table.
    let frame = f.local(ValTy::I32);
    let analysis = resumable.then(|| suspend::analyze(body, names));
    let mut lw = Lw {
        f,
        layout,
        index,
        file,
        slots,
        data: Vec::new(),
        sites: Vec::new(),
        out: vec![Vec::new()],
        frame,
        unit: &body.unit,
        ret: body.ret,
        fails: body.fails,
        body,
        res: None,
        defer_flags: BTreeMap::new(),
        for_slots: BTreeMap::new(),
        for_items: BTreeMap::new(),
        defer_bodies: BTreeMap::new(),
        defer_blocks: Vec::new(),
        plain: 0,
        names,
        context_ends: Vec::new(),
        loops: Vec::new(),
        next_label: 0,
        texts: Vec::new(),
        bulk: None,
        owned: BTreeMap::new(),
        peek: false,
    };
    lw.emit(Inst::Set(
        frame,
        Expr::Load {
            ty: MemTy::I32,
            addr: Operand::Local(CTX),
            offset: ctx_offset(body.unit_index),
        },
    ));
    // Every `for` and `defer` of the body has its slot from the start, found by its
    // statement: a `defer`'s body is lowered once for each way out of its block,
    // and each time its loops and its own `defer`s are the same ones. The flags are
    // cleared: a fresh call has reached no `defer`.
    let made = suspend::slots(&body.stmts);
    for key in made.fors {
        let place = lw.temp(ValTy::I64);
        lw.for_slots.insert(key, place);
    }
    for (key, k, ty) in made.for_items {
        let slots = flat(ty).into_iter().map(|t| lw.temp(t)).collect();
        lw.for_items.insert((key, k), (ty, slots));
    }
    for (key, body) in made.defers {
        let flag = lw.temp(ValTy::I32);
        lw.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        lw.defer_flags.insert(key, flag);
        lw.defer_bodies.insert(key, body);
    }
    // Each list a local grows owns no rows when the call starts, a resumed call
    // too, until an `add` or an `xs[i] = v` copies them.
    for id in grown_lists(&body.stmts) {
        let flag = lw.temp(ValTy::I32);
        lw.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        lw.owned.insert(id, flag);
    }
    let mut wait_sites = Vec::new();
    if let (Some(analysis), Some(mode)) = (analysis, mode) {
        let fid = suspend::function_id(&body.qualified);
        for s in &analysis.sites {
            let p = lw.pos(s.range);
            wait_sites.push(WaitSite {
                function: fid,
                site: s.id,
                layout: s.layout,
                name: s.name.clone(),
                function_name: body.qualified.clone(),
                line: p.line,
            });
        }
        let param_tys: Vec<Ty> = body.params.iter().map(|p| body.local(*p).ty).collect();
        wait_sites.push(WaitSite {
            function: fid,
            site: suspend::start_site_id(&body.qualified),
            layout: suspend::start_layout(&param_tys, names),
            name: suspend::START_SITE.into(),
            function_name: body.qualified.clone(),
            line: pos(body.header).line,
        });
        lw.begin_resumable(analysis, mode, fid);
    }
    lw.open_block();
    for s in &body.stmts {
        lw.stmt(s);
    }
    lw.close_block();
    if !body.ret.eq(&Ty::Unit) && !body.ret.is_error() {
        // The checker makes a function that gives a value end with `return`.
        lw.emit(Inst::Trap);
    } else if body.fails.is_some() {
        // Falling off the end of a function that can fail is its success.
        let mut vals = vec![Operand::I32(-1)];
        vals.extend(fail_flat(body.fails).into_iter().map(zero_of));
        lw.emit(Inst::Return(vals));
    } else if lw.res.is_some() {
        lw.emit(Inst::Return(vec![Operand::I32(0)]));
    }
    let mut code = lw.out.pop().expect("the body");
    if lw.next_label > 0 {
        resolve_labels(&mut code, &mut Vec::new());
    }
    lw.f.body = code;
    crate::opt::function(&mut lw.f);
    Lowered {
        label: (body.qualified.clone(), pos(body.header)),
        function: lw.f,
        data: lw.data,
        sites: lw.sites,
        sites_wait: wait_sites,
        texts: lw.texts,
    }
}

/// The `var` locals of `stmts` a list is changed in by name: added to
/// (`xs.add(v)`) or written at a place (`xs[i] = v`).
fn grown_lists(stmts: &[Stmt]) -> std::collections::BTreeSet<u32> {
    use patina_sema::thir::Node;
    let mut out = std::collections::BTreeSet::new();
    patina_sema::thir::walk(stmts, &mut |n| {
        match n {
            Node::Expr(e) => {
                if let TK::ListAdd { local, .. } = &e.kind {
                    out.insert(local.0);
                }
            }
            Node::Stmt(s) => {
                if let Some(id) = list_set_in_place(s) {
                    out.insert(id.0);
                }
            }
        }
        true
    });
    out
}

/// The local of `xs[i] = v` (or `xs[i] += v`) on a `var` local `xs`.
fn list_set_in_place(s: &Stmt) -> Option<LocalId> {
    let Stmt::Assign {
        place: Place::Local(id),
        op: None,
        value,
        ..
    } = s
    else {
        return None;
    };
    match &value.kind {
        TK::ListSet { list, .. } if matches!(list.kind, TK::Local(l) if l == *id) => Some(*id),
        _ => None,
    }
}

struct Lw<'a> {
    f: Function,
    layout: &'a FrameLayout,
    index: &'a LineIndex,
    file: u32,
    slots: Vec<Vec<Local>>,
    data: Vec<Vec<u8>>,
    sites: Vec<SrcPos>,
    /// Instruction lists being filled, innermost last.
    out: Vec<Vec<Inst>>,
    /// The unit's frame.
    frame: Local,
    /// The body's unit's name.
    unit: &'a str,
    ret: Ty,
    fails: Option<Ty>,
    body: &'a TypedBody,
    /// A function that waits: how it resumes.
    res: Option<Res>,
    /// Each `defer`'s flag (reached and not yet run), by where the `defer` starts.
    defer_flags: BTreeMap<u32, Local>,
    /// Each `for` loop's place (which item is next), by where the loop starts.
    for_slots: BTreeMap<u32, Local>,
    /// The items of each `for` loop that are worked out before its first pass (all
    /// but literals), by loop and place in the list: the type and the slots.
    for_items: BTreeMap<(u32, u32), (Ty, Vec<Local>)>,
    /// Each `defer`'s body, by where the `defer` starts.
    defer_bodies: BTreeMap<u32, &'a [Stmt]>,
    /// Open blocks, innermost last: the `defer`s each has reached, by where each
    /// starts.
    defer_blocks: Vec<Vec<u32>>,
    /// Inside a statement with no wait site: no guards are needed.
    plain: u32,
    /// The mod's names: an enum's cases (for `.name`), and how a layout spells a
    /// type.
    names: &'a Names,
    /// The context blocks with entries ([`Names::contexts`]) the code being lowered
    /// is in, innermost last: for each, how many `defer` blocks were open when it
    /// began, and its end entry. A `return` ends each after the defers of the
    /// blocks inside it and before those of the blocks around.
    context_ends: Vec<(usize, String)>,
    /// The loops the code being lowered is in, innermost last [M8].
    loops: Vec<LoopLabels>,
    /// The next label a `break` or `continue` can go to.
    next_label: u32,
    /// The text templates lowered, for [`Lowered::texts`].
    texts: Vec<(String, String, u32)>,
    /// A list operation's bulk read, while its closure is lowered
    /// [lists-seams S7].
    bulk: Option<Bulk>,
    /// Each `var` local a list is added to or written at a place in
    /// ([`Lw::expr_list_add`], [`Lw::list_set_owned`]): where the rows it alone
    /// holds start, or 0 when it may share them. `xs[i] = v` writes such rows where
    /// they are; any other use of the local, a new value in it and every wait set it
    /// back to 0, so the next write copies once. `add` keeps it: rows [`crate::lists::PUSH`] copied
    /// are the local's own, and rows it grew in place stay so. (`add` grows rows in
    /// place whenever they end the heap, owned or not: no other holder sees past its
    /// own count.)
    owned: BTreeMap<u32, Local>,
    /// The local being read is a list whose rows the read keeps no hold on (a
    /// count, an item): its [`Lw::owned`] stays.
    peek: bool,
}

/// The values of one var read from every entity of a list before a list
/// operation's closure runs over it ([`crate::bulk_entry`]): the closure's
/// parameter, the var's getter, where the values are (one row of the var's flat
/// values a list item), and which item the closure is on [lists-seams S7].
#[derive(Clone)]
struct Bulk {
    param: LocalId,
    getter: String,
    values: Local,
    ty: Ty,
    item: Option<Local>,
}

/// Where a `break` and a `continue` of a loop go, and how many blocks were open
/// when its body began (theirs are the `defer`s a way out of the body runs) [M8].
///
/// A way out is a branch to a label, `Inst::Br(LABEL + id)`, and its label stands
/// first in the block it leaves (`label_mark`): the block around the loop for a
/// `break`, the block around its body for a `continue`. Once the body is built,
/// `resolve_labels` makes each branch the depth it is and takes the marks out, so
/// nothing past [`lower_body`] sees either. A loop with no `break` has no mark,
/// and one with no `continue` no block around its body: such a loop is what it
/// was before there were ways out.
#[derive(Clone, Copy)]
struct LoopLabels {
    brk: Option<u32>,
    cont: Option<u32>,
    defers: usize,
}

/// Where branches to labels start: far past any depth code can nest to.
const LABEL: u32 = 1 << 30;

/// The mark that names the block it stands first in as label `id`.
fn label_mark(id: u32) -> Inst {
    Inst::Pos(SrcPos {
        file: u32::MAX,
        line: id,
        col: 0,
    })
}

/// The label a list's first instruction names, taken out of the list.
fn take_label(list: &mut Vec<Inst>) -> Option<u32> {
    match list.first() {
        Some(Inst::Pos(p)) if p.file == u32::MAX => {
            let id = p.line;
            list.remove(0);
            Some(id)
        }
        _ => None,
    }
}

/// Each branch to a label made the depth from it to its block, and every mark taken
/// out: `around` holds the label of each block, loop and `if` the list is inside,
/// innermost last (none for one that has none).
fn resolve_labels(list: &mut [Inst], around: &mut Vec<Option<u32>>) {
    for inst in list {
        match inst {
            Inst::Block(b) | Inst::Loop(b) => {
                let id = take_label(b);
                around.push(id);
                resolve_labels(b, around);
                around.pop();
            }
            Inst::If {
                then, otherwise, ..
            } => {
                around.push(None);
                resolve_labels(then, around);
                resolve_labels(otherwise, around);
                around.pop();
            }
            Inst::Br(d) | Inst::BrIf(_, d) if *d >= LABEL => {
                let id = *d - LABEL;
                let at = around
                    .iter()
                    .rposition(|l| *l == Some(id))
                    .expect("a way out is inside the loop it leaves");
                *d = (around.len() - 1 - at) as u32;
            }
            _ => {}
        }
    }
}

/// Whether a `break` and a `continue` in `body` are its own loop's: not in a loop
/// inside it.
fn exits_of(body: &[Stmt]) -> (bool, bool) {
    use patina_sema::thir::Node;
    let (mut brk, mut cont) = (false, false);
    patina_sema::thir::walk(body, &mut |n| match n {
        Node::Stmt(Stmt::Break { .. }) => {
            brk = true;
            false
        }
        Node::Stmt(Stmt::Continue { .. }) => {
            cont = true;
            false
        }
        Node::Stmt(
            Stmt::While { .. } | Stmt::For { .. } | Stmt::ForIn { .. } | Stmt::ForMap { .. },
        ) => false,
        _ => true,
    });
    (brk, cont)
}

/// How a resumable function resumes (module docs of [`crate::suspend`]).
struct Res {
    analysis: Analysis,
    /// The site being resumed, or 0 when running.
    rs: Local,
    fid: u32,
    /// Compiler-made values' slots.
    hidden: BTreeMap<Hidden, Local>,
}

const CTX: Local = Local(0);
const SELF_HANDLE: Local = Local(1);
const SELF_ID: Local = Local(2);

impl Lw<'_> {
    fn emit(&mut self, i: Inst) {
        self.out.last_mut().expect("an open list").push(i);
    }

    /// `if cond { then } else { otherwise }`. Built here and not where it is
    /// asked for: an `Inst` is over a hundred bytes, and a function that lowers a
    /// level of nesting should not hold one for each `if` it emits (call K).
    fn emit_if(&mut self, cond: Operand, then: Vec<Inst>, otherwise: Vec<Inst>) {
        self.emit(Inst::If {
            cond,
            then,
            otherwise,
        });
    }

    /// Every instruction of `list`, where the code is being written.
    fn emit_all(&mut self, list: Vec<Inst>) {
        self.out.last_mut().expect("an open list").extend(list);
    }

    /// Each of `vals` into its slot of `slots`.
    fn set_all(&mut self, slots: &[Local], vals: Vec<Operand>) {
        for (o, x) in slots.iter().zip(vals) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
    }

    /// A statement starts here: a row of the line table.
    fn emit_pos(&mut self, r: TextRange) {
        let p = self.pos(r);
        self.emit(Inst::Pos(p));
    }

    /// `stmts` as a block, written where the code is being written. What nests
    /// goes through here and the other small functions of its kind (`stmt`,
    /// `stmt_plain`, `block`): each keeps only what it needs across the level
    /// below, and what a statement emits before and after is built in functions
    /// that have returned by then (call K).
    fn statements_here(&mut self, stmts: &[Stmt]) {
        self.open_block();
        for s in stmts {
            self.stmt(s);
        }
        self.close_block();
    }

    /// Leave the loop when `cond` is false: `depth` is the block around the loop.
    fn leave_unless(&mut self, cond: Operand, depth: u32) {
        let stop = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, cond));
        self.emit(Inst::BrIf(stop, depth));
    }

    /// The end of a loop's body: round again, and the loop is closed.
    fn loop_end(&mut self) {
        self.emit(Inst::Br(0));
        let l = self.out.pop().expect("the loop");
        self.emit_loop(l);
    }

    /// `block { loop { body } }`: a `br 0` in the body goes round again, a `br 1`
    /// leaves.
    fn emit_loop(&mut self, body: Vec<Inst>) {
        self.emit(Inst::Block(vec![Inst::Loop(body)]));
    }

    /// The labels a loop over `body` needs: one for a `break` and one for a
    /// `continue`, when the body has one [M8].
    fn loop_labels(&mut self, body: &[Stmt]) -> LoopLabels {
        let (brk, cont) = exits_of(body);
        let mut label = |wanted: bool| {
            wanted.then(|| {
                self.next_label += 1;
                self.next_label - 1
            })
        };
        let brk = label(brk);
        let cont = label(cont);
        LoopLabels {
            brk,
            cont,
            defers: self.defer_blocks.len(),
        }
    }

    /// A loop's body, where a `continue` leaves the block around it.
    fn loop_body(&mut self, body: &[Stmt], labels: LoopLabels) {
        self.loops.push(labels);
        match labels.cont {
            Some(id) => {
                self.out.push(vec![label_mark(id)]);
                self.statements_here(body);
                let b = self.out.pop().expect("the body");
                self.emit(Inst::Block(b));
            }
            None => self.statements_here(body),
        }
        self.loops.pop();
    }

    /// The end of a loop's code: round again, and the loop is closed in the block a
    /// `break` leaves.
    fn loop_close(&mut self, labels: LoopLabels) {
        self.emit(Inst::Br(0));
        let l = self.out.pop().expect("the loop");
        match labels.brk {
            Some(id) => self.emit(Inst::Block(vec![label_mark(id), Inst::Loop(l)])),
            None => self.emit_loop(l),
        }
    }

    /// `break` and `continue`: the `defer`s of the blocks the body opened run, and
    /// the code goes to the loop's label [M8, H5].
    fn stmt_loop_exit(&mut self, s: &Stmt) {
        let l = *self
            .loops
            .last()
            .expect("the checker keeps `break` and `continue` in loops");
        let to = self.defer_blocks.len();
        self.run_defers(l.defers, to);
        let id = match s {
            Stmt::Break { .. } => l.brk,
            _ => l.cont,
        }
        .expect("a loop has the label its body asks for");
        self.emit(Inst::Br(LABEL + id));
    }

    fn pos(&self, r: TextRange) -> SrcPos {
        let lc = self.index.line_col(r.start);
        SrcPos {
            file: self.file,
            line: lc.line,
            col: lc.col,
        }
    }

    /// `local` may share its rows from here on: its next `xs[i] = v` copies them,
    /// unless an `add` copies them first.
    fn disown(&mut self, local: LocalId) {
        if let Some(&flag) = self.owned.get(&local.0) {
            self.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        }
    }

    /// Every local's list may share its rows from here on.
    fn disown_all(&mut self) {
        let flags: Vec<Local> = self.owned.values().copied().collect();
        for flag in flags {
            self.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        }
    }

    /// A list read for its count or an item: a local is read where it is kept,
    /// keeping its rows its own, as the read hands out no hold on them.
    fn list_operand(&mut self, list: &TE) -> Vec<Operand> {
        if !matches!(list.kind, TK::Local(_)) {
            return self.expr(list);
        }
        self.peek = true;
        let v = self.expr(list);
        self.peek = false;
        v
    }

    fn temp(&mut self, ty: ValTy) -> Local {
        self.f.local(ty)
    }

    fn set(&mut self, ty: ValTy, e: Expr) -> Operand {
        let t = self.temp(ty);
        self.emit(Inst::Set(t, e));
        Operand::Local(t)
    }

    fn data(&mut self, bytes: Vec<u8>) -> DataId {
        if let Some(i) = self.data.iter().position(|d| *d == bytes) {
            return DataId(i as u32);
        }
        self.data.push(bytes);
        DataId(self.data.len() as u32 - 1)
    }

    fn fault_if(&mut self, cond: Operand, reason: String, at: TextRange) {
        let pos = self.pos(at);
        self.sites.push(pos);
        let site = self.sites.len() as u32 - 1;
        self.emit_if(
            cond,
            vec![Inst::Fault {
                site,
                reason,
                subject: Some(Operand::Local(SELF_ID)),
                text: None,
            }],
            vec![],
        );
    }

    /// The statements of a block of code, lowered in order.
    fn statements(&mut self, stmts: &[Stmt]) -> Vec<Inst> {
        self.out.push(Vec::new());
        self.open_block();
        for s in stmts {
            self.stmt(s);
        }
        self.close_block();
        self.out.pop().expect("the block")
    }

    /// A statement. In a function that waits, a statement with no site runs only
    /// when the call isn't resuming; one with sites takes the resume to them.
    fn stmt(&mut self, s: &Stmt) {
        if self.res.is_none() || self.plain > 0 {
            return self.stmt_plain(s);
        }
        self.stmt_guarded(s)
    }

    /// A statement of a function that waits, behind its guard.
    fn stmt_guarded(&mut self, s: &Stmt) {
        let (a, b) = self.sites_in(s.range());
        let go = self.guard(a, b);
        self.out.push(Vec::new());
        if a == b {
            self.plain += 1;
            self.stmt_plain(s);
            self.plain -= 1;
        } else {
            self.stmt_sites(s);
        }
        let then = self.out.pop().expect("the statement");
        self.emit_if(go, then, vec![]);
    }

    /// Whether a statement holding sites `a..b` runs: when the call is running, or
    /// when the site resumed is in it.
    fn guard(&mut self, a: u32, b: u32) -> Operand {
        let running = self.running();
        if a == b {
            return running;
        }
        let into = self.resuming_in(a, b);
        self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, running, into))
    }

    fn stmt_plain(&mut self, s: &Stmt) {
        self.emit_pos(s.range());
        match s {
            Stmt::Let { .. } => self.stmt_let(s),
            Stmt::Assign { .. } => self.stmt_assign(s),
            Stmt::If { .. } => self.stmt_if(s),
            Stmt::Expr(..) => self.stmt_expr(s),
            Stmt::Emit { .. } => self.stmt_emit(s),
            Stmt::Return { .. } => self.stmt_return(s),
            Stmt::While { .. } => self.stmt_while(s),
            Stmt::For { .. } => self.stmt_for(s),
            Stmt::ForIn { .. } => self.stmt_for_in(s),
            Stmt::Defer { .. } => self.stmt_defer(s),
            Stmt::IfLet { .. } => self.stmt_if_let(s),
            Stmt::Fail { .. } => self.stmt_fail(s),
            Stmt::Context { .. } => self.stmt_context(s),
            Stmt::Break { .. } | Stmt::Continue { .. } => self.stmt_loop_exit(s),
            Stmt::MapSet { .. } => self.stmt_map_set(s),
            Stmt::ForMap { .. } => self.stmt_for_map(s),
            Stmt::ForMapAt { .. } => self.stmt_for_map_at(s),
        }
    }

    /// `for thing in list`: each item in turn, read from where the list is. The
    /// list is as it was when the loop started [M8]: nothing changes it.
    fn stmt_for_in(&mut self, s: &Stmt) {
        let Stmt::ForIn {
            local, list, body, ..
        } = s
        else {
            unreachable!("`stmt_for_in` lowers its own kind")
        };
        if self.each_call(*local, list, body) {
            return;
        }
        let v = self.expr(list);
        let item = list.ty.item().unwrap_or(Ty::Error);
        let stride = list_stride(item);
        let (at, n, i) = (
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
        );
        self.emit(Inst::Set(at, Expr::Op(v[0].clone())));
        self.emit(Inst::Set(n, Expr::Op(v[1].clone())));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        let labels = self.loop_labels(body);
        // block { loop { if i >= n { leave } item; body; next; again } }
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), Operand::Local(n)),
        );
        self.emit(Inst::BrIf(done, 1));
        let vals = self.load_row(item, Operand::Local(at), 0);
        self.bind(*local, vals);
        self.loop_body(body, labels);
        self.emit(Inst::Set(
            at,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(at),
                Operand::I32(stride as i32),
            ),
        ));
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_close(labels);
    }

    /// `for t in things { t.f(a, b) }`, the call the body's only statement, as one
    /// call of [`crate::trait_each_entry`] [lists-seams S6]: when the things are
    /// narrow, the call can't fail, and its arguments are constants or the body's
    /// locals other than `t` (which nothing in the loop changes, so they are worked
    /// out once). The meaning is the loop's: each thing in list order, and the
    /// first the host refuses fails the run at the call. The caller's frames go to
    /// the host around it, as another mod's thing may come back to the mod.
    fn each_call(&mut self, local: LocalId, list: &TE, body: &[Stmt]) -> bool {
        if wide_things() || !matches!(list.ty.item(), Some(Ty::Thing(_))) {
            return false;
        }
        let [Stmt::Expr(call)] = body else {
            return false;
        };
        let TK::TraitCall {
            thing,
            name,
            args,
            fails: None,
            ..
        } = &call.kind
        else {
            return false;
        };
        if !matches!(thing.kind, TK::Local(l) if l == local) {
            return false;
        }
        let steady = |a: &TE| match &a.kind {
            TK::Int(_) | TK::Float(_) | TK::Bool(_) | TK::Str(_) | TK::EnumCase(..) => true,
            TK::Local(l) => *l != local,
            _ => false,
        };
        if !args.iter().all(steady) {
            return false;
        }
        let v = self.expr(list);
        let mut flat_args = vec![v[0].clone(), v[1].clone()];
        for a in args {
            flat_args.extend(self.expr(a));
        }
        self.emit_pos(call.range);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::FLUSH_FRAMES.into()),
            args: vec![Operand::Local(CTX)],
            results: vec![],
        });
        self.emit(Inst::Call {
            callee: Callee::Func(crate::trait_each_entry(name)),
            args: flat_args,
            results: vec![],
        });
        self.emit(Inst::Call {
            callee: Callee::Func(crate::RELOAD_FRAMES.into()),
            args: vec![Operand::Local(CTX)],
            results: vec![],
        });
        true
    }

    /// A value's flat values from the cells at `at + offset`, eight bytes each. A map
    /// kept in the row is held twice from here on, by the row and by who reads it
    /// ([`Self::share_map`]).
    fn load_row(&mut self, ty: Ty, at: Operand, offset: u32) -> Vec<Operand> {
        let vals: Vec<Operand> = flat(ty)
            .into_iter()
            .enumerate()
            .map(|(k, t)| {
                let (mem, vt) = cell_of(t);
                self.set(
                    vt,
                    Expr::Load {
                        ty: mem,
                        addr: at.clone(),
                        offset: offset + 8 * k as u32,
                    },
                )
            })
            .collect();
        self.share_map(ty, &vals);
        vals
    }

    /// A value's flat values into the cells at `at + offset`.
    fn store_row(&mut self, ty: Ty, at: Operand, offset: u32, vals: Vec<Operand>) {
        for ((k, t), v) in flat(ty).into_iter().enumerate().zip(vals) {
            self.emit(Inst::Store {
                ty: cell_of(t).0,
                addr: at.clone(),
                offset: offset + 8 * k as u32,
                value: v,
            });
        }
    }

    /// A map var's key and value types, and where its rows are and how many [A5].
    fn map_rows(&mut self, var: usize) -> (Ty, Ty, Operand, Operand) {
        let slot = self.layout.var(var);
        let (key, value) = match slot.ty {
            Ty::Map(kv) => *kv,
            _ => (Ty::Int, Ty::Error),
        };
        let v = self.load_slot(slot);
        (key, value, v[0].clone(), v[1].clone())
    }

    /// Row `index` of rows `stride` bytes apart from `rows`.
    fn row_at(&mut self, rows: Operand, index: Operand, stride: u32) -> Operand {
        let off = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Mul, ValTy::I32, index, Operand::I32(stride as i32)),
        );
        self.set(ValTy::I32, Expr::Bin(BinOp::Add, ValTy::I32, rows, off))
    }

    /// The row of `key` in a map's rows, or -1: an int is the same int, a string
    /// the same bytes, a player the same lasting id [rung 13].
    fn map_find(
        &mut self,
        key_ty: Ty,
        rows: Operand,
        n: Operand,
        stride: u32,
        key: &[Operand],
    ) -> Operand {
        let at = self.temp(ValTy::I32);
        let (find, key) = match key_ty {
            Ty::Str => (crate::maps::FIND_TEXT, key.get(..2)),
            t if t.is_narrowed() => (crate::maps::FIND_NARROWED, key.get(1..3)),
            // An entity by its lasting id, not this run's handle [lang-core-4].
            t if t.is_carrier() => (crate::maps::FIND_ENTITY, key.get(1..2)),
            _ => (crate::maps::FIND, key.get(..1)),
        };
        let mut args = vec![rows, n, Operand::I32(stride as i32)];
        args.extend(key.unwrap_or_default().iter().cloned());
        self.emit(Inst::Call {
            callee: Callee::Func(find.into()),
            args,
            results: vec![at],
        });
        Operand::Local(at)
    }

    /// A map var's rows replaced by new ones. An upgrade answers with the vars it
    /// set [O5].
    fn map_store(&mut self, var: usize, rows: Operand, n: Operand) {
        self.write_place(Place::Var(var), vec![rows, n]);
        if self.body.kind == BodyKind::Upgrade {
            self.emit(Inst::Call {
                callee: Callee::Func(UPGRADE_MARK.into()),
                args: vec![Operand::I32(var as i32)],
                results: vec![],
            });
        }
    }

    /// `listings[id] = value`: the entry put in place of what the key held, or
    /// added after the others [A5]: in place when the rows are this run's and no
    /// loop reads them ([`crate::maps`]).
    fn stmt_map_set(&mut self, s: &Stmt) {
        let Stmt::MapSet {
            var, key, value, ..
        } = s
        else {
            unreachable!("`stmt_map_set` lowers its own kind")
        };
        let k = self.expr(key);
        let v = self.expr(value);
        let said = (self.key_text(key), s.range());
        self.map_put(*var, k, v, said);
    }

    /// A map's key as written, for what a fault says: `next_id`.
    fn key_text(&self, key: &TE) -> String {
        match &key.kind {
            TK::Local(id) => self.body.local(*id).name.clone(),
            TK::Int(n) => n.to_string(),
            _ => "…".into(),
        }
    }

    /// The name of var `var` of the body's unit.
    fn var_name(&self, var: usize) -> String {
        self.names
            .vars
            .get(usize::from(self.body.unit_index))
            .and_then(|v| v.get(var))
            .cloned()
            .unwrap_or_default()
    }

    /// A type in words with its article, for what a fault says: `a listing`.
    fn a_named(&self, ty: Ty) -> String {
        let name = match ty {
            Ty::Struct(s) => s.name.clone(),
            Ty::Host(h) => self
                .names
                .host_types
                .get(usize::from(h.id))
                .cloned()
                .unwrap_or_default(),
            Ty::Conserved(a) => self
                .names
                .conserved
                .get(usize::from(a))
                .cloned()
                .unwrap_or_default(),
            _ => String::new(),
        };
        let mut words = String::new();
        for (i, c) in name.chars().enumerate() {
            if c.is_uppercase() && i > 0 {
                words.push(' ');
            }
            words.extend(c.to_lowercase());
        }
        let an = words.starts_with(['a', 'e', 'i', 'o', 'u']);
        format!("{} {words}", if an { "an" } else { "a" })
    }

    /// The cell a map entry's unique part is kept in, `listings/7`, as text the
    /// run makes [A5]. When the entry's struct holds more than one, each field's is
    /// its own, `listings/7/price` (lang-core-4).
    fn entry_cell(&mut self, var: usize, key: Operand, field: Option<&str>) -> (Operand, Operand) {
        let name = self.var_name(var);
        let mut pieces = vec![self.words(&format!("{name}/")), self.int_text(key)];
        if let Some(f) = field {
            pieces.push(self.words(&format!("/{f}")));
        }
        let t = self.text_of(pieces);
        (t[0].clone(), t[1].clone())
    }

    /// The amounts among `vals`, the entry of `key` in map var `var` that code looks at
    /// and doesn't take: each a look at what its cell holds now, which only `.value`
    /// reads (P0720 refuses the rest). A look is the place in the run's memory the
    /// amount is written at, with [`LOOK`] set, where a held value is a handle.
    fn look_at_conserved(&mut self, var: usize, ty: Ty, key: Operand, vals: &mut [Operand]) {
        let parts = unique_parts(ty);
        let own_cells = parts.len() > 1;
        for (off, leaf, field) in parts {
            if !matches!(leaf, Ty::Conserved(_)) {
                continue;
            }
            let field = field.as_deref().filter(|_| own_cells);
            let (p, len) = self.entry_cell(var, key.clone(), field);
            let holds = self.temp(ValTy::I64);
            self.emit(Inst::Conserved {
                op: ConservedOp::ValueOfAt {
                    unit: self.unit.to_string(),
                },
                args: vec![Operand::Local(SELF_ID), p, len],
                results: vec![holds],
            });
            let at = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(crate::runtime::ALLOC.into()),
                args: vec![Operand::I32(8), Operand::I32(8)],
                results: vec![at],
            });
            self.emit(Inst::Store {
                ty: MemTy::I64,
                addr: Operand::Local(at),
                offset: 0,
                value: Operand::Local(holds),
            });
            vals[off] = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Or,
                    ValTy::I32,
                    Operand::Local(at),
                    Operand::I32(LOOK),
                ),
            );
        }
    }

    /// How much the held value `held` is, or a look at one ([`Self::look_at_conserved`]),
    /// which a struct's function may be given in the struct.
    fn held_value(&mut self, held: Operand) -> Operand {
        let v = self.temp(ValTy::I64);
        let read = Inst::Conserved {
            op: ConservedOp::HeldValue,
            args: vec![held.clone()],
            results: vec![v],
        };
        let look = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I32, held.clone(), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        let at = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::And, ValTy::I32, held, Operand::I32(!LOOK)),
        );
        self.emit(Inst::Set(
            v,
            Expr::Load {
                ty: MemTy::I64,
                addr: at,
                offset: 0,
            },
        ));
        let looked = self.out.pop().expect("the branch");
        self.emit_if(look, looked, vec![read]);
        Operand::Local(v)
    }

    fn map_put(
        &mut self,
        var: usize,
        key: Vec<Operand>,
        mut value: Vec<Operand>,
        said: (String, TextRange),
    ) {
        let Some(k) = key.first().cloned() else {
            return;
        };
        let (key_ty, ty, rows, n) = self.map_rows(var);
        let key = self.key_values(key_ty, key);
        let stride = map_stride(key_ty, ty);
        let at = self.map_find(key_ty, rows.clone(), n.clone(), stride, &key);
        let there = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, at.clone(), Operand::I32(0)),
        );
        // A value that is one of a kind goes into the entry's cell, and its row
        // shows it (its kind and count) without holding it. Putting one where one
        // is would lose it: the run fails at the line (Q8). So does putting a unique
        // struct of plain values where one is, though no cell keeps it: the checker
        // alone conserves it, and a value put in its place would end it unseen [A6].
        let parts = unique_parts(ty);
        let own_cells = parts.len() > 1;
        if ty.is_unique() {
            let (m, (k_text, range)) = (self.var_name(var), said);
            let reason = match parts.first().map(|(_, leaf, field)| (*leaf, field.clone())) {
                // Coins are a quantity: "already holds coins".
                Some((Ty::Conserved(a), None)) => format!(
                    "`{m}[{k_text}]` already holds {}: putting more there would lose them.",
                    self.names
                        .conserved
                        .get(usize::from(a))
                        .map_or(String::new(), |n| n.to_lowercase())
                ),
                field => format!(
                    "`{m}[{k_text}]` already holds {}: putting another there would lose {}.",
                    self.a_named(ty),
                    field
                        .and_then(|(_, f)| f)
                        .filter(|_| !own_cells)
                        .map_or("it".to_string(), |f| format!("its {f}"))
                ),
            };
            self.fault_if(there.clone(), reason, range);
        }
        if !parts.is_empty() {
            for (off, _, field) in &parts {
                let field = field.as_deref().filter(|_| own_cells);
                let (p, len) = self.entry_cell(var, k.clone(), field);
                if let Some(held) = value.get(*off).cloned() {
                    self.emit(Inst::Conserved {
                        op: ConservedOp::PutAt {
                            unit: self.unit.to_string(),
                        },
                        args: vec![Operand::Local(SELF_ID), p, len, held],
                        results: vec![],
                    });
                    value[*off] = Operand::I32(0);
                }
            }
        }
        let extra = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, there.clone()));
        let new = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::maps::ROOM.into()),
            args: vec![rows, n.clone(), Operand::I32(stride as i32), extra.clone()],
            results: vec![new],
        });
        // Its own row, or one after the others.
        let index = self.temp(ValTy::I32);
        self.emit_if(
            there.clone(),
            vec![Inst::Set(index, Expr::Op(at))],
            vec![Inst::Set(index, Expr::Op(n.clone()))],
        );
        // A row put in place of another is not the one decoded ([`crate::maps`]).
        let header = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Local(new),
                Operand::I32(crate::maps::HEADER),
            ),
        );
        let low = self.set(
            ValTy::I32,
            Expr::Load {
                ty: MemTy::I32,
                addr: header.clone(),
                offset: crate::maps::LOW_AT,
            },
        );
        let lower = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtU, ValTy::I32, Operand::Local(index), low),
        );
        let both = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::And, ValTy::I32, there.clone(), lower),
        );
        self.emit_if(
            both,
            vec![Inst::Store {
                ty: MemTy::I32,
                addr: header,
                offset: crate::maps::LOW_AT,
                value: Operand::Local(index),
            }],
            vec![],
        );
        let row = self.row_at(Operand::Local(new), Operand::Local(index), stride);
        self.store_row(Self::key_stored(key_ty), row.clone(), 0, key);
        self.store_row(ty, row, key_width(key_ty), value);
        let count = self.set(ValTy::I32, Expr::Bin(BinOp::Add, ValTy::I32, n, extra));
        self.map_store(var, Operand::Local(new), count);
    }

    /// `for id, listing in listings`: each entry in the order it was put in, from
    /// the rows the map had when the loop began [A5].
    fn stmt_for_map(&mut self, s: &Stmt) {
        let Stmt::ForMap {
            key,
            value,
            var,
            body,
            ..
        } = s
        else {
            unreachable!("`stmt_for_map` lowers its own kind")
        };
        let (key_ty, ty, rows, n) = self.map_rows(*var);
        let stride = map_stride(key_ty, ty);
        // The loop reads these rows: a change while it does is made in new ones.
        let some = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, rows.clone(), Operand::I32(0)),
        );
        let flag = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                rows.clone(),
                Operand::I32(crate::maps::HEADER - crate::maps::READ_AT as i32),
            ),
        );
        self.emit_if(
            some,
            vec![Inst::Store {
                ty: MemTy::I32,
                addr: flag,
                offset: 0,
                value: Operand::I32(1),
            }],
            vec![],
        );
        let (at, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(at, Expr::Op(rows)));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        let labels = self.loop_labels(body);
        // block { loop { if i >= n { leave } entry; body; next; again } }
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), n),
        );
        self.emit(Inst::BrIf(done, 1));
        let k = self.load_row(key_ty, Operand::Local(at), 0);
        let k_value = k.first().cloned();
        self.bind(*key, k);
        let mut vals = self.load_row(ty, Operand::Local(at), key_width(key_ty));
        if let Some(k) = k_value {
            self.look_at_conserved(*var, ty, k, &mut vals);
        }
        self.bind(*value, vals);
        self.loop_body(body, labels);
        self.emit(Inst::Set(
            at,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(at),
                Operand::I32(stride as i32),
            ),
        ));
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_close(labels);
    }

    /// `for k, v in m` over a map that is not read through its unit var: each
    /// entry in the order it was put in, from the rows the map had when the loop
    /// began [A5; lang-core-2].
    fn stmt_for_map_at(&mut self, s: &Stmt) {
        let Stmt::ForMapAt {
            key,
            value,
            map,
            body,
            ..
        } = s
        else {
            unreachable!("`stmt_for_map_at` lowers its own kind")
        };
        let Some((key_ty, ty)) = map.ty.map_types() else {
            return;
        };
        let v = self.map_value_rows(map);
        let (rows, n) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(rows, Expr::Op(v[0].clone())));
        self.emit(Inst::Set(n, Expr::Op(v[1].clone())));
        let stride = map_stride(key_ty, ty);
        // The loop reads these rows: a change while it does is made in new ones.
        self.share_map(map.ty, &[Operand::Local(rows)]);
        let (at, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(at, Expr::Op(Operand::Local(rows))));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        let labels = self.loop_labels(body);
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), Operand::Local(n)),
        );
        self.emit(Inst::BrIf(done, 1));
        let k = self.load_row(key_ty, Operand::Local(at), 0);
        self.bind(*key, k);
        let vals = self.load_row(ty, Operand::Local(at), key_width(key_ty));
        self.bind(*value, vals);
        self.loop_body(body, labels);
        self.emit(Inst::Set(
            at,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(at),
                Operand::I32(stride as i32),
            ),
        ));
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_close(labels);
    }

    /// `listings[id]`, `listings.contains(id)`, `listings.remove(id)` [A5].
    fn expr_map_key(&mut self, e: &TE) -> Vec<Operand> {
        let TK::MapKey { op, var, key } = &e.kind else {
            unreachable!("`expr_map_key` lowers its own kind")
        };
        let ks = self.expr(key);
        let Some(k) = ks.first().cloned() else {
            return vec![];
        };
        let (key_ty, ty, rows, n) = self.map_rows(*var);
        let ks = self.key_values(key_ty, ks);
        let stride = map_stride(key_ty, ty);
        let at = self.map_find(key_ty, rows.clone(), n.clone(), stride, &ks);
        let there = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, at.clone(), Operand::I32(0)),
        );
        if *op == MapOp::Contains {
            return vec![there];
        }
        // `none`, unless the key has a row.
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        for (o, x) in outs.iter().zip(none_of(e.ty)) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        self.out.push(Vec::new());
        let row = self.row_at(rows.clone(), at.clone(), stride);
        let mut vals = self.load_row(ty, row, key_width(key_ty));
        // Taken out, a value that is one of a kind comes out of the entry's cell:
        // the run holds it now [A5, A6].
        let parts = if *op == MapOp::Remove {
            unique_parts(ty)
        } else {
            self.look_at_conserved(*var, ty, k.clone(), &mut vals);
            Vec::new()
        };
        let own_cells = parts.len() > 1;
        for (off, leaf, field) in parts {
            let field = field.as_deref().filter(|_| own_cells);
            let (p, len) = self.entry_cell(*var, k.clone(), field);
            let count = match leaf {
                // A stack: its count, which its row shows.
                Ty::Host(_) => vals.get(off + 3).cloned().unwrap_or(Operand::I64(0)),
                _ => {
                    let v = self.temp(ValTy::I64);
                    self.emit(Inst::Conserved {
                        op: ConservedOp::ValueOfAt {
                            unit: self.unit.to_string(),
                        },
                        args: vec![Operand::Local(SELF_ID), p.clone(), len.clone()],
                        results: vec![v],
                    });
                    Operand::Local(v)
                }
            };
            let (status, held) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
            self.emit(Inst::Conserved {
                op: ConservedOp::TakeAt {
                    unit: self.unit.to_string(),
                },
                args: vec![Operand::Local(SELF_ID), p, len, count],
                results: vec![status, held],
            });
            // The take's status: -1 taken, 0 the cell holds less, 1 another run
            // this tick holds it.
            let short = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(status),
                    Operand::I32(0),
                ),
            );
            let busy = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::GtS,
                    ValTy::I32,
                    Operand::Local(status),
                    Operand::I32(0),
                ),
            );
            let m = self.var_name(*var);
            let k_text = self.key_text(key);
            let what = match leaf {
                Ty::Conserved(a) => self
                    .names
                    .conserved
                    .get(usize::from(a))
                    .map_or(String::new(), |n| n.to_lowercase()),
                _ => self.a_named(leaf),
            };
            self.fault_if(
                short,
                format!(
                    "`{m}[{k_text}]` shows {what} its cell doesn't hold: the entry and its cell disagree"
                ),
                e.range,
            );
            self.fault_if(
                busy,
                format!("`{m}[{k_text}]` is held by another run this tick"),
                e.range,
            );
            vals[off] = Operand::Local(held);
        }
        for (o, x) in outs.iter().zip(some_of(ty, vals)) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        if *op == MapOp::Remove {
            let new = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(crate::maps::CUT.into()),
                args: vec![rows, n.clone(), Operand::I32(stride as i32), at],
                results: vec![new],
            });
            let count = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Sub, ValTy::I32, n, Operand::I32(1)),
            );
            self.map_store(*var, Operand::Local(new), count);
        }
        let found = self.out.pop().expect("the branch");
        self.emit_if(there, found, vec![]);
        outs.into_iter().map(Operand::Local).collect()
    }

    /// `listings.count`, `.keys` and `.values` [A5]: a list of the keys or the
    /// values is new, in the order the entries were put in.
    fn expr_map_all(&mut self, e: &TE) -> Vec<Operand> {
        let TK::MapAll { op, var } = &e.kind else {
            unreachable!("`expr_map_all` lowers its own kind")
        };
        let (key_ty, ty, rows, n) = self.map_rows(*var);
        let kw = key_width(key_ty);
        let (offset, width, out) = match op {
            MapAll::Count => {
                return vec![self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, n))];
            }
            MapAll::Keys => (0, kw, list_stride(key_ty)),
            MapAll::Values => (kw, 8 * flat(ty).len() as u32, list_stride(ty)),
        };
        let list = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::maps::COLUMN.into()),
            args: vec![
                rows,
                n.clone(),
                Operand::I32(map_stride(key_ty, ty) as i32),
                Operand::I32(offset as i32),
                Operand::I32(width as i32),
                Operand::I32(out as i32),
            ],
            results: vec![list],
        });
        vec![Operand::Local(list), n]
    }

    fn stmt_let(&mut self, s: &Stmt) {
        let Stmt::Let { local, init, .. } = s else {
            unreachable!("`stmt_let` lowers its own kind")
        };
        let vals = self.expr(init);
        self.bind(*local, vals);
    }

    fn stmt_assign(&mut self, s: &Stmt) {
        let Stmt::Assign {
            place, op, value, ..
        } = s
        else {
            unreachable!("`stmt_assign` lowers its own kind")
        };
        // A range's own count (`i#`, a name no source can write) goes up by one
        // only when it is below the range's end, so it cannot pass the largest
        // int: the check every other `+` on an int makes is left out [T4].
        if let (Place::Local(id), Some(TB::Add), TK::Int(1)) = (place, op, &value.kind)
            && self.body.local(*id).name.ends_with('#')
            && let [count] = self.slots[id.0 as usize][..]
        {
            self.emit(Inst::Set(
                count,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I64,
                    Operand::Local(count),
                    Operand::I64(1),
                ),
            ));
            return;
        }
        if let Some(id) = list_set_in_place(s)
            && let Some(&flag) = self.owned.get(&id.0)
        {
            self.list_set_owned(id, flag, value);
            return;
        }
        let rhs = self.expr(value);
        let new = self.assigned(*place, *op, value, rhs);
        self.write_place(*place, new);
        // An upgrade answers with the vars it set [O5].
        if let (Place::Var(i), BodyKind::Upgrade) = (place, self.body.kind) {
            self.emit(Inst::Call {
                callee: Callee::Func(UPGRADE_MARK.into()),
                args: vec![Operand::I32(*i as i32)],
                results: vec![],
            });
        }
    }

    fn stmt_if(&mut self, s: &Stmt) {
        let Stmt::If {
            cond,
            then,
            otherwise,
            ..
        } = s
        else {
            unreachable!("`stmt_if` lowers its own kind")
        };
        let c = self.expr(cond);
        let then = self.statements(then);
        let otherwise = self.statements(otherwise);
        self.emit_if(c[0].clone(), then, otherwise);
    }

    fn stmt_expr(&mut self, s: &Stmt) {
        let Stmt::Expr(e) = s else {
            unreachable!("`stmt_expr` lowers its own kind")
        };
        self.expr(e);
    }

    fn stmt_emit(&mut self, s: &Stmt) {
        let Stmt::Emit {
            name, public, args, ..
        } = s
        else {
            unreachable!("`stmt_emit` lowers its own kind")
        };
        let mut values = Vec::new();
        for a in args {
            values.extend(self.expr(a));
        }
        self.emit(Inst::Emit {
            unit: self.unit.to_string(),
            event: name.clone(),
            public: *public,
            subject: Operand::Local(SELF_ID),
            args: values,
        })
    }

    fn stmt_return(&mut self, s: &Stmt) {
        let Stmt::Return { value, .. } = s else {
            unreachable!("`stmt_return` lowers its own kind")
        };
        let vals = match value {
            Some(v) => self.expr(v),
            None => vec![],
        };
        self.ret(vals);
    }

    fn stmt_while(&mut self, s: &Stmt) {
        let Stmt::While {
            cond, body, step, ..
        } = s
        else {
            unreachable!("`stmt_while` lowers its own kind")
        };
        let labels = self.loop_labels(body);
        // block { loop { if !cond { leave } body; step; again } }
        self.out.push(Vec::new());
        self.while_test(cond, 1);
        self.loop_body(body, labels);
        for st in step {
            self.stmt(st);
        }
        self.loop_close(labels);
    }

    /// A `while`'s test: leave the loop (the block `depth` out) when it is false.
    fn while_test(&mut self, cond: &TE, depth: u32) {
        let c = self.expr(cond);
        self.leave_unless(c[0].clone(), depth);
    }

    fn stmt_for(&mut self, s: &Stmt) {
        let Stmt::For {
            local,
            items,
            body,
            range,
        } = s
        else {
            unreachable!("`stmt_for` lowers its own kind")
        };
        let i = self.for_slots[&range.start];
        let labels = self.loop_labels(body);
        self.for_head(range.start, *local, items, i);
        self.loop_body(body, labels);
        self.for_next(i, labels);
    }

    /// A `for` up to its body: its place and its items, then in the loop the test
    /// and the item for this pass.
    fn for_head(&mut self, key: u32, local: LocalId, items: &[TE], i: Local) {
        self.emit(Inst::Set(i, Expr::Op(Operand::I64(0))));
        self.for_items_first(key, items);
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::GeS,
                ValTy::I64,
                Operand::Local(i),
                Operand::I64(items.len() as i64),
            ),
        );
        self.emit(Inst::BrIf(done, 1));
        self.for_item(key, local, items, i);
    }

    /// After a `for`'s body: the next item, round again.
    fn for_next(&mut self, i: Local, labels: LoopLabels) {
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(i), Operand::I64(1)),
        ));
        self.loop_close(labels);
    }

    fn stmt_defer(&mut self, s: &Stmt) {
        let Stmt::Defer { range, .. } = s else {
            unreachable!("`stmt_defer` lowers its own kind")
        };
        let d = range.start;
        let flag = self.defer_flags[&d];
        self.emit(Inst::Set(flag, Expr::Op(Operand::I32(1))));
        if let Some(b) = self.defer_blocks.last_mut() {
            b.push(d);
        }
    }

    fn stmt_if_let(&mut self, s: &Stmt) {
        let Stmt::IfLet {
            local,
            value,
            with,
            then,
            otherwise,
            ..
        } = s
        else {
            unreachable!("`stmt_if_let` lowers its own kind")
        };
        let v = self.expr(value);
        let (some, inner) = self.let_some(value.ty, v, with);
        self.out.push(Vec::new());
        self.bind(*local, inner);
        let t = self.statements(then);
        for x in t {
            self.emit(x);
        }
        let then = self.out.pop().expect("the branch");
        let otherwise = self.statements(otherwise);
        self.emit_if(some, then, otherwise);
    }

    fn stmt_fail(&mut self, s: &Stmt) {
        let Stmt::Fail { case, values, .. } = s else {
            unreachable!("`stmt_fail` lowers its own kind")
        };
        let mut vals = vec![Operand::I32(i32::from(*case))];
        vals.extend(flat(self.ret).into_iter().map(zero_of));
        // The case's values where its error lays them out, the others zero [A3].
        let mut carried: Vec<Operand> = fail_flat(self.fails).into_iter().map(zero_of).collect();
        if let Some(err @ Ty::Payload(_)) = self.fails {
            let (start, _) = case_span(err, usize::from(*case));
            let mut at = start - 1;
            for v in values {
                for x in self.expr(v) {
                    carried[at] = x;
                    at += 1;
                }
            }
        }
        vals.extend(carried);
        // A failing function's `defer`s run too, inside the run its failure undoes,
        // so the undo covers them [H5, A2].
        if self.has_defers() {
            let kept = self.unwind(vals);
            self.emit(Inst::Return(kept));
            return;
        }
        self.end_context_blocks();
        self.emit(Inst::Return(vals));
    }

    /// A context block of the host's: between its begin and end entries, run only
    /// when the begin gives nonzero (Manifold's `server { }` runs on the server and
    /// the presser's machine skips it [P2]); a context with no entries always runs
    /// where its code does.
    fn stmt_context(&mut self, s: &Stmt) {
        let Stmt::Context { context, body, .. } = s else {
            unreachable!("`stmt_context` lowers its own kind")
        };
        let Some(entries) = self.names.contexts.get(context) else {
            let b = self.statements(body);
            self.emit(Inst::Block(b));
            return;
        };
        let begin = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(entries.begin.clone()),
            args: vec![],
            results: vec![begin],
        });
        self.context_ends
            .push((self.defer_blocks.len(), entries.end.clone()));
        let mut b = self.statements(body);
        self.context_ends.pop();
        b.push(Inst::Call {
            callee: Callee::Func(entries.end.clone()),
            args: vec![],
            results: vec![],
        });
        self.emit_if(Operand::Local(begin), b, vec![]);
    }

    /// What `place op= value` puts in the place, `rhs` being the value's operands:
    /// the right side is worked out first, then the place is read and the operator
    /// applied, so the place is never held across a call or a wait (call A).
    fn assigned(
        &mut self,
        place: Place,
        op: Option<TB>,
        value: &TE,
        rhs: Vec<Operand>,
    ) -> Vec<Operand> {
        match op {
            None => rhs,
            Some(bop) if value.ty.is_floating() => {
                let cur = self.read_place(place);
                let o = match bop {
                    TB::Sub => BinOp::Sub,
                    TB::Mul => BinOp::Mul,
                    // `/=` on a float or a quantity [C6].
                    TB::FDiv => BinOp::DivS,
                    _ => BinOp::Add,
                };
                vec![self.set(
                    ValTy::F64,
                    Expr::Bin(o, ValTy::F64, cur[0].clone(), rhs[0].clone()),
                )]
            }
            Some(bop) => {
                let cur = self.read_place(place);
                vec![self.int_op(bop, cur[0].clone(), rhs[0].clone(), value.range)]
            }
        }
    }

    /// Before leaving the function from inside context blocks with entries: end
    /// each, innermost first.
    fn end_context_blocks(&mut self) {
        for (_, end) in self.context_ends.clone().into_iter().rev() {
            self.emit(Inst::Call {
                callee: Callee::Func(end),
                args: vec![],
                results: vec![],
            });
        }
    }

    /// `if let x = v` (with units `with`): whether the branch runs, and the
    /// value it binds.
    fn let_some(&mut self, ty: Ty, v: Vec<Operand>, with: &[String]) -> (Operand, Vec<Operand>) {
        // A value that is always there is narrowed by its units alone [F2].
        let some = match ty {
            Ty::Opt(_) => self.is_some(ty, &v),
            _ => Operand::I32(1),
        };
        let inner = self.unwrap_opt(ty, v);
        if with.is_empty() {
            return (some, inner);
        }
        // Its units are its body's: a player kept by id is found first.
        let inner = self.found_player(ty.inner().unwrap_or(ty), inner);
        // An entity is its handle and durable id; the handle reaches its parts. A
        // player's parts are its body's: the last two of its values, where a call
        // on it goes too ([`TK::BodyOf`]).
        let handle = match ty.inner().unwrap_or(ty) {
            t if t.is_narrowed() => inner.get(inner.len().saturating_sub(2)),
            _ => inner.first(),
        }
        .cloned()
        .unwrap_or(Operand::I64(0));
        let ok = self.temp(ValTy::I32);
        self.emit(Inst::Set(ok, Expr::Op(some.clone())));
        let mut checks = Vec::new();
        for c in with {
            let has = self.temp(ValTy::I32);
            checks.push(Inst::If {
                cond: Operand::Local(ok),
                then: vec![
                    Inst::Call {
                        callee: Callee::Func(has_unit_entry(c)),
                        args: vec![handle.clone()],
                        results: vec![has],
                    },
                    Inst::Set(ok, Expr::Op(Operand::Local(has))),
                ],
                otherwise: vec![],
            });
        }
        for c in checks {
            self.emit(c);
        }
        (Operand::Local(ok), inner)
    }

    /// The value inside a `T?` that isn't `none`.
    fn unwrap_opt(&mut self, ty: Ty, mut v: Vec<Operand>) -> Vec<Operand> {
        match ty {
            Ty::Opt(t) if !t.has_niche() && !v.is_empty() => {
                v.remove(0);
                v
            }
            _ => v,
        }
    }

    /// A value kept as cells, one flat value each [A4, F1].
    fn load_cells(&mut self, slot: Slot) -> Vec<Operand> {
        let frame = Operand::Local(self.frame);
        flat(slot.ty)
            .into_iter()
            .enumerate()
            .map(|(k, t)| {
                let ty = match t {
                    ValTy::I32 => MemTy::I32,
                    ValTy::I64 => MemTy::I64,
                    _ => MemTy::F64,
                };
                let load = Expr::Load {
                    ty,
                    addr: frame.clone(),
                    offset: slot.offset + crate::frame::SLOT * k as u32,
                };
                self.set(if ty == MemTy::F64 { ValTy::F64 } else { t }, load)
            })
            .collect()
    }

    fn read_place(&mut self, place: Place) -> Vec<Operand> {
        match place {
            Place::Local(id) => {
                self.disown(id);
                self.slots[id.0 as usize]
                    .iter()
                    .map(|l| Operand::Local(*l))
                    .collect()
            }
            Place::Var(i) => self.load_slot(self.layout.var(i)),
            // A place of the host's own: read as its read node, its key the node's
            // fixed value.
            Place::Host(p) => {
                let node = patina_sema::thir::HostExpr {
                    node: p.read,
                    args: Vec::new(),
                    imm: vec![patina_sema::thir::HostImm::Text((*p.key).clone())],
                };
                self.host_node(&node, &[], p.ty)
            }
        }
    }

    fn write_place(&mut self, place: Place, vals: Vec<Operand>) {
        match place {
            // A place of the host's own: written as its write node, the value its
            // one arg.
            Place::Host(p) => {
                let node = patina_sema::thir::HostExpr {
                    node: p.write,
                    args: Vec::new(),
                    imm: vec![patina_sema::thir::HostImm::Text((*p.key).clone())],
                };
                self.host_node(&node, &vals, Ty::Unit);
            }
            Place::Local(id) => {
                self.disown(id);
                let ls = self.slots[id.0 as usize].clone();
                for (l, v) in ls.into_iter().zip(vals) {
                    self.emit(Inst::Set(l, Expr::Op(v)));
                }
            }
            Place::Var(i) => {
                let slot = self.layout.var(i);
                let frame = Operand::Local(self.frame);
                match stored(slot.ty) {
                    Stored::I64 => self.emit(Inst::Store {
                        ty: MemTy::I64,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::F64 => self.emit(Inst::Store {
                        ty: MemTy::F64,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::I32 => self.emit(Inst::Store {
                        ty: MemTy::I32,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::Bytes => {
                        for (k, v) in vals.into_iter().enumerate() {
                            self.emit(Inst::Store {
                                ty: MemTy::I32,
                                addr: frame.clone(),
                                offset: slot.offset + 4 * k as u32,
                                value: v,
                            });
                        }
                    }
                    Stored::Cells(_) => {
                        for ((k, t), v) in flat(slot.ty).into_iter().enumerate().zip(vals) {
                            let ty = match t {
                                ValTy::I32 => MemTy::I32,
                                ValTy::I64 => MemTy::I64,
                                _ => MemTy::F64,
                            };
                            self.emit(Inst::Store {
                                ty,
                                addr: frame.clone(),
                                offset: slot.offset + crate::frame::SLOT * k as u32,
                                value: v,
                            });
                        }
                    }
                }
                self.mark_written(i);
            }
        }
    }

    /// In a unit with a map var, var `var` is marked written, so its part is
    /// written back ([`crate::frame::FrameLayout::dirty`]).
    fn mark_written(&mut self, var: usize) {
        let Some(at) = self.layout.dirty else { return };
        let frame = Operand::Local(self.frame);
        let was = self.set(
            ValTy::I64,
            Expr::Load {
                ty: MemTy::I64,
                addr: frame.clone(),
                offset: at,
            },
        );
        let now = self.set(
            ValTy::I64,
            Expr::Bin(
                BinOp::Or,
                ValTy::I64,
                was,
                Operand::I64(crate::frame::FrameLayout::dirty_bit(var) as i64),
            ),
        );
        self.emit(Inst::Store {
            ty: MemTy::I64,
            addr: frame,
            offset: at,
            value: now,
        });
    }

    /// A setting's value. (A function of its own: the dispatcher's frame is paid at
    /// every level of nesting, so a kind's locals live in its own function.)
    fn expr_setting(&mut self, i: usize, at: TextRange) -> Vec<Operand> {
        let slot = self.layout.setting(i);
        self.asset_setting(slot);
        let v = self.load_slot(slot);
        // A setting pointing at a placed thing (or a team) is never optional: read
        // unset, it fails the run naming it [M1]. Not a read the checker made itself
        // (an empty range: whether an event came from it), which only compares.
        if !self.layout.tool
            && !at.is_empty()
            && matches!(slot.ty, Ty::Host(h) if h.repr == Repr::Placed)
        {
            let unset = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I64, v[0].clone(), Operand::I64(0)),
            );
            let name = self.setting_name(i);
            self.fault_if(
                unset,
                format!("`{name}` is not set: it points at a placed thing, picked in the viewport"),
                at,
            );
        }
        v
    }

    /// The name of setting `i` of the unit being lowered.
    fn setting_name(&self, i: usize) -> String {
        let ci = self.body.unit_index as usize;
        self.names
            .settings
            .get(ci)
            .and_then(|s| s.get(i).cloned())
            .unwrap_or_else(|| format!("setting {i}"))
    }

    /// Before a setting is read: when it is an asset (or an optional asset, or a
    /// list of them) the backend keeps as its dense id until it is read
    /// ([`Names::kept_assets`]), make it its key now, once a run (criterion 4's C05).
    /// Its slot says whether it still is: a negative length (or count).
    fn asset_setting(&mut self, slot: Slot) {
        if self.layout.tool || self.names.kept_assets.is_empty() {
            return;
        }
        let kept = |t: Ty| matches!(t, Ty::Host(h) if self.names.kept_assets.contains(&h.id));
        let (form, h, len_at) = match slot.ty {
            Ty::Host(h) if kept(slot.ty) => ("key", h, slot.offset + 4),
            Ty::Opt(t) if kept(*t) && matches!(stored(slot.ty), Stored::Cells(3)) => {
                let Ty::Host(h) = *t else { unreachable!() };
                ("opt", h, slot.offset + 2 * crate::frame::SLOT)
            }
            Ty::List(t) if kept(*t) => {
                let Ty::Host(h) = *t else { unreachable!() };
                ("list", h, slot.offset + 4)
            }
            _ => return,
        };
        let frame = Operand::Local(self.frame);
        let len = self.set(
            ValTy::I32,
            Expr::Load {
                ty: MemTy::I32,
                addr: frame.clone(),
                offset: len_at,
            },
        );
        let still = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I32, len, Operand::I32(0)),
        );
        self.emit(Inst::If {
            cond: still,
            then: vec![Inst::Call {
                callee: Callee::Func(format!("{}{form}.{}", crate::ASSET_SETTING, h.id)),
                args: vec![frame, Operand::I32(slot.offset as i32)],
                results: vec![],
            }],
            otherwise: vec![],
        });
    }

    /// A var's or setting's value from the frame.
    fn load_slot(&mut self, slot: Slot) -> Vec<Operand> {
        let frame = Operand::Local(self.frame);
        let load = |ty, offset| Expr::Load {
            ty,
            addr: frame.clone(),
            offset,
        };
        let stored_vals = match stored(slot.ty) {
            Stored::Cells(_) => return self.load_cells(slot),
            Stored::I64 => vec![self.set(ValTy::I64, load(MemTy::I64, slot.offset))],
            Stored::F64 => vec![self.set(ValTy::F64, load(MemTy::F64, slot.offset))],
            Stored::I32 => vec![self.set(ValTy::I32, load(MemTy::I32, slot.offset))],
            Stored::Bytes => vec![
                self.set(ValTy::I32, load(MemTy::I32, slot.offset)),
                self.set(ValTy::I32, load(MemTy::I32, slot.offset + 4)),
            ],
        };
        // A part is kept by its name; its value is the entity's part.
        match slot.ty {
            Ty::Host(h) if h.repr == Repr::EntityName => {
                let mut v = vec![Operand::Local(SELF_HANDLE), Operand::Local(SELF_ID)];
                v.extend(stored_vals);
                v
            }
            _ => stored_vals,
        }
    }

    /// An integer operation, with the faults the language defines.
    fn int_op(&mut self, op: TB, a: Operand, b: Operand, at: TextRange) -> Operand {
        if crate::opt::enabled()
            && let Some(r) = self.int_op_const(op, &a, &b, at)
        {
            return r;
        }
        let simple = match op {
            TB::Add => Some(BinOp::Add),
            TB::Sub => Some(BinOp::Sub),
            TB::Mul => Some(BinOp::Mul),
            _ => None,
        };
        if let Some(o) = simple {
            let r = self.set(ValTy::I64, Expr::Bin(o, ValTy::I64, a.clone(), b.clone()));
            let over = match op {
                TB::Add => self.add_overflowed(a, b, r.clone()),
                TB::Sub => self.sub_overflowed(a, b, r.clone()),
                _ => self.mul_overflowed(a, b, r.clone()),
            };
            self.fault_if(
                over,
                format!(
                    "`{}` overflowed: the result doesn't fit in an int",
                    op.symbol()
                ),
                at,
            );
            return r;
        }
        match op {
            TB::Div | TB::Rem => {
                let zero = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I64, b.clone()));
                let what = if op == TB::Div { "`div`" } else { "`%`" };
                self.fault_if(zero, format!("{what} by zero"), at);
                let min = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, a.clone(), Operand::I64(i64::MIN)),
                );
                let neg1 = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(-1)),
                );
                let both = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, min, neg1));
                if op == TB::Div {
                    self.fault_if(
                        both,
                        "`div` overflowed: the smallest int divided by -1".into(),
                        at,
                    );
                    // Truncated quotient, then one less when the signs differ and
                    // something was left over: rounding down.
                    let q = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::DivS, ValTy::I64, a.clone(), b.clone()),
                    );
                    let r = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::RemS, ValTy::I64, a.clone(), b.clone()),
                    );
                    let fix = self.round_down_needed(r, b);
                    let fix64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, fix));
                    self.set(ValTy::I64, Expr::Bin(BinOp::Sub, ValTy::I64, q, fix64))
                } else {
                    // MIN % -1 is 0; wasm traps on it, so answer it directly.
                    let out = self.temp(ValTy::I64);
                    let r = self.temp(ValTy::I64);
                    self.out.push(Vec::new());
                    self.emit(Inst::Set(
                        r,
                        Expr::Bin(BinOp::RemS, ValTy::I64, a.clone(), b.clone()),
                    ));
                    let fix = self.round_down_needed(Operand::Local(r), b.clone());
                    let fix64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, fix));
                    let add = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::Mul, ValTy::I64, fix64, b.clone()),
                    );
                    self.emit(Inst::Set(
                        out,
                        Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(r), add),
                    ));
                    let otherwise = self.out.pop().expect("the branch");
                    self.emit_if(
                        both,
                        vec![Inst::Set(out, Expr::Op(Operand::I64(0)))],
                        otherwise,
                    );
                    Operand::Local(out)
                }
            }
            _ => unreachable!("not an int operation: {op:?}"),
        }
    }

    /// [`Self::int_op`] with one constant operand, when the constant decides the
    /// checks: the same value for every input, failing exactly where the general
    /// code fails, at the same site and in the same words, with fewer operators
    /// (`patina_ir::opt`). `None` leaves it to the general code: two constants (the
    /// optimiser folds them), a constant dividend, a divisor of 0 or -1.
    ///
    /// - `+`, `-`, `*`: the other operand's range for which the result fits is
    ///   worked out here, and only a side of it that an int can pass is checked: one
    ///   comparison, or for both sides one unsigned one (`x - lo` past `hi - lo`).
    /// - `div` and `%` by a power of two are an arithmetic shift and a mask, which
    ///   round down for every int [B8]; by another constant they need no check, and
    ///   rounding down is one shift of the remainder's sign.
    fn int_op_const(&mut self, op: TB, a: &Operand, b: &Operand, at: TextRange) -> Option<Operand> {
        let k = |o: &Operand| match o {
            Operand::I64(n) => Some(*n),
            _ => None,
        };
        let (ka, kb) = (k(a), k(b));
        if ka.is_some() == kb.is_some() {
            return None;
        }
        let bin = |o: BinOp, x: Operand, y: Operand| Expr::Bin(o, ValTy::I64, x, y);
        let (min, max) = (i128::from(i64::MIN), i128::from(i64::MAX));
        match op {
            TB::Add | TB::Sub | TB::Mul => {
                // The other operand, and the range of it for which the result fits.
                let (x, lo, hi) = match (op, ka, kb) {
                    (TB::Add, Some(c), _) => (b, min - i128::from(c), max - i128::from(c)),
                    (TB::Add, _, Some(c)) => (a, min - i128::from(c), max - i128::from(c)),
                    (TB::Sub, _, Some(c)) => (a, min + i128::from(c), max + i128::from(c)),
                    (TB::Sub, Some(c), _) => (b, i128::from(c) - max, i128::from(c) - min),
                    (_, Some(c), _) | (_, _, Some(c)) => {
                        let x = if ka.is_some() { b } else { a };
                        let c = i128::from(c);
                        match c.cmp(&0) {
                            std::cmp::Ordering::Equal => (x, min, max),
                            std::cmp::Ordering::Greater => (x, ceil_div(min, c), floor_div(max, c)),
                            std::cmp::Ordering::Less => (x, ceil_div(max, c), floor_div(min, c)),
                        }
                    }
                    _ => return None,
                };
                let o = match op {
                    TB::Add => BinOp::Add,
                    TB::Sub => BinOp::Sub,
                    _ => BinOp::Mul,
                };
                let r = self.set(ValTy::I64, bin(o, a.clone(), b.clone()));
                let x = x.clone();
                let over = match (lo > min, hi < max) {
                    (false, false) => None,
                    (true, false) => {
                        Some(self.set(ValTy::I32, bin(BinOp::LtS, x, Operand::I64(lo as i64))))
                    }
                    (false, true) => {
                        Some(self.set(ValTy::I32, bin(BinOp::GtS, x, Operand::I64(hi as i64))))
                    }
                    (true, true) => {
                        let off = self.set(ValTy::I64, bin(BinOp::Sub, x, Operand::I64(lo as i64)));
                        let span = (hi - lo + 1) as u64 as i64;
                        Some(self.set(ValTy::I32, bin(BinOp::GeU, off, Operand::I64(span))))
                    }
                };
                if let Some(over) = over {
                    self.fault_if(
                        over,
                        format!(
                            "`{}` overflowed: the result doesn't fit in an int",
                            op.symbol()
                        ),
                        at,
                    );
                }
                Some(r)
            }
            TB::Div | TB::Rem => {
                let d = kb?;
                if d == 0 || d == -1 {
                    return None;
                }
                let a = a.clone();
                if d == 1 {
                    return Some(if op == TB::Div { a } else { Operand::I64(0) });
                }
                if d > 1 && d & (d - 1) == 0 {
                    return Some(if op == TB::Div {
                        let k = i64::from(d.trailing_zeros());
                        self.set(ValTy::I64, bin(BinOp::ShrS, a, Operand::I64(k)))
                    } else {
                        self.set(ValTy::I64, bin(BinOp::And, a, Operand::I64(d - 1)))
                    });
                }
                // Truncated, then one less (or the divisor more) when the
                // remainder's sign is not the divisor's: `s` is -1 then, else 0.
                let r = self.set(ValTy::I64, bin(BinOp::RemS, a.clone(), Operand::I64(d)));
                let s = if d > 0 {
                    self.set(ValTy::I64, bin(BinOp::ShrS, r.clone(), Operand::I64(63)))
                } else {
                    let neg = self.set(ValTy::I64, bin(BinOp::Sub, Operand::I64(0), r.clone()));
                    self.set(ValTy::I64, bin(BinOp::ShrS, neg, Operand::I64(63)))
                };
                Some(if op == TB::Div {
                    let q = self.set(ValTy::I64, bin(BinOp::DivS, a, Operand::I64(d)));
                    self.set(ValTy::I64, bin(BinOp::Add, q, s))
                } else {
                    let fix = self.set(ValTy::I64, bin(BinOp::And, s, Operand::I64(d)));
                    self.set(ValTy::I64, bin(BinOp::Add, r, fix))
                })
            }
            _ => None,
        }
    }

    /// Whether `a + b`, which wrapped to `r`, overflowed: both operands have the
    /// same sign and the result's differs, `((a ^ r) & (b ^ r)) < 0`.
    fn add_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let ar = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, r.clone()));
        let br = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, b, r));
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ar, br));
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        )
    }

    /// Whether `a - b`, which wrapped to `r`, overflowed: the operands' signs differ
    /// and the result's differs from `a`'s, `((a ^ b) & (a ^ r)) < 0`.
    fn sub_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let ab = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a.clone(), b));
        let ar = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, r));
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ab, ar));
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        )
    }

    /// Whether `a * b`, which wrapped to `r`, overflowed. With `a` 0 it cannot; with
    /// `a` -1 it does only for the smallest int; otherwise it did when `r div a`
    /// is not `b` (a division that cannot trap: `a` is neither 0 nor -1).
    fn mul_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let out = self.temp(ValTy::I32);
        self.emit(Inst::Set(out, Expr::Op(Operand::I32(0))));
        let zero = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I64, a.clone()));
        let neg1 = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, a.clone(), Operand::I64(-1)),
        );
        // a == -1: overflow exactly when b is the smallest int.
        self.out.push(Vec::new());
        let min = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(i64::MIN)),
        );
        self.emit(Inst::Set(out, Expr::Op(min)));
        let when_neg1 = self.out.pop().expect("the branch");
        // Otherwise: r div a != b.
        self.out.push(Vec::new());
        let q = self.set(ValTy::I64, Expr::Bin(BinOp::DivS, ValTy::I64, r, a));
        let differs = self.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::I64, q, b));
        self.emit(Inst::Set(out, Expr::Op(differs)));
        let otherwise = self.out.pop().expect("the branch");
        self.emit_if(
            zero,
            vec![],
            vec![Inst::If {
                cond: neg1,
                then: when_neg1,
                otherwise,
            }],
        );
        Operand::Local(out)
    }

    /// `r != 0 && (r < 0) != (b < 0)`, as an `i32`.
    fn round_down_needed(&mut self, r: Operand, b: Operand) -> Operand {
        let nz = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I64, r.clone(), Operand::I64(0)),
        );
        let rneg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, r, Operand::I64(0)),
        );
        let bneg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, b, Operand::I64(0)),
        );
        let differ = self.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::I32, rneg, bneg));
        self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, nz, differ))
    }

    /// An expression: each kind is lowered by a function of its own, called with `e`
    /// (call K). In a debug build every value an arm builds in place takes a slot
    /// of this frame, which every level of nesting pays: what a kind gives is built
    /// in [`Self::expr_leaf`] or a function of its own, not in an arm here.
    fn expr(&mut self, e: &TE) -> Vec<Operand> {
        match &e.kind {
            TK::OldField(..) => self.expr_old_field(e),
            TK::Some(..) => self.expr_some(e),
            TK::There(..) => self.expr_there(e),
            TK::OptOr { .. } => self.expr_opt_or(e),
            TK::OptExit { .. } => self.expr_opt_exit(e),
            // An int as the float of the same value (`total / among`) [B8].
            TK::ToFloat(..) => self.expr_to_float(e),
            TK::ToInt(..) => self.expr_to_int(e),
            TK::Maths(..) => self.expr_maths(e),
            TK::Int(..) | TK::Float(..) | TK::Bool(..) => self.expr_leaf(e),
            TK::ModLoaded(..) => self.expr_mod_loaded(e),
            TK::Str(..) | TK::Asset(..) => self.expr_str(e),
            TK::EnumCase(..) => self.expr_leaf(e),
            TK::StructLit { .. } => self.expr_struct_lit(e),
            TK::Field { .. } => self.expr_field(e),
            TK::CaseValue { .. } => self.expr_case_value(e),
            TK::ToTrait { .. } => self.expr_to_trait(e),
            TK::VecOp(..) => self.expr_vec_op(e),
            TK::VecWith(..) => self.expr_vec_with(e),
            TK::ScriptCall { name, arg } => self.expr_script_call(name, arg),
            TK::Local(..) => self.expr_local(e),
            TK::Var(i) => self.expr_var(*i),
            TK::Setting(i) => self.expr_setting(*i, e.range),
            TK::SelfEntity => vec![Operand::Local(SELF_HANDLE), Operand::Local(SELF_ID)],
            TK::Host(h) => self.expr_host(h, e.ty),
            TK::Need(_) => vec![],
            // Client code's read of a needed unit's var: client units are
            // not built yet (the build refuses them before lowering), so this never
            // runs.
            TK::NeedVar { .. } | TK::NeedSetting { .. } => self.expr_need_var(e),
            TK::RemoteRead { .. } => self.expr_remote_read(e),
            TK::Unary(..) => self.expr_unary(e),
            TK::Binary(op, a, b) => self.binary(*op, a, b, e.range),
            TK::BodyOf(..) => self.expr_body_of(e),
            TK::DataAll { kind } => self.expr_data_all(*kind),
            TK::DataRevision { .. } | TK::EmptyList => self.expr_leaf(e),
            TK::ListAdd { local, item } => self.expr_list_add(*local, item),
            TK::ListAt { .. } => self.expr_list_at(e),
            TK::MapAt { .. } => self.expr_map_at(e),
            TK::MapPut { .. } => self.expr_map_put(e),
            TK::MapAllOf { .. } => self.expr_map_all_of(e),
            TK::EmptyMap => self.expr_leaf(e),
            TK::MapOf(_) => self.expr_map_of(e),
            TK::Destroy(..) => self.expr_destroy(e),
            TK::ListItem { list, index } => self.expr_list_item(list, index),
            TK::ListSet { .. } => self.expr_list_set(e),
            TK::ListEdit { .. } => self.expr_list_edit(e),
            TK::Print {
                level,
                text,
                memory,
            } => self.expr_print(*level, text, *memory, e.range),
            TK::StrOp { op, s, arg } => self.expr_str_op(*op, s, arg.as_deref()),
            TK::AddUnit { entity, unit } => self.expr_add(entity, *unit),
            TK::PlacedEntity(p) => self.expr_placed_entity(p),
            TK::HostCall {
                missing: Some(..), ..
            } => self.expr_host_call_missing(e),
            TK::Random { .. } => self.expr_random(e),
            TK::HostCall { missing: None, .. } => self.expr_host_call(e),
            TK::Call {
                waits: Some(..), ..
            }
            | TK::RemoteCall {
                waits: Some(..), ..
            } => self.expr_call_waits(e),
            TK::Call { .. } => self.expr_call(e),
            TK::RemoteCall { .. } => self.expr_remote_call(e),
            TK::Mint { .. } => self.expr_mint(e),
            TK::ConservedVar { .. } => self.expr_conserved_var(e),
            TK::ConservedHeld { .. } => self.expr_conserved_held(e),
            TK::Try(..) => self.expr_try(e),
            TK::OrElse { .. } => self.expr_or_else(e),
            TK::OrExit { .. } => self.expr_or_exit(e),
            TK::Match { .. } => self.expr_match(e),
            TK::If { .. } => self.expr_if(e),
            TK::None => self.expr_leaf(e),
            TK::OptChain { .. } => self.expr_opt_chain(e),
            TK::EnumName(..) => self.expr_enum_name(e),
            TK::TraitName(x) => self.expr_trait_name(x),
            TK::TraitNames(x) => self.expr_trait_names(x),
            TK::Interp(parts) => self.interp(parts, e),
            TK::Start { .. } => self.expr_start(e),
            TK::Wait(..) => self.expr_wait(e),
            TK::Query { .. } => self.expr_query(e),
            TK::TraitCall { .. } => self.expr_trait_call(e),
            TK::ThingEntity(..) => self.expr_thing_entity(e),
            TK::ThingHandle(..) => self.expr_thing_handle(e),
            TK::ThingOn(..) => self.expr_thing_on(e),
            // `self` as a thing of its unit: the entity, and its unit's
            // offer (a wide thing: its handle, its offer and its lasting id).
            TK::OwnThing { entity, offer } => {
                let v = self.expr(entity);
                let offer = Operand::I64(*offer as i64);
                if wide_things() {
                    let zero = Operand::I64(0);
                    vec![
                        v[0].clone(),
                        offer,
                        v[1].clone(),
                        zero.clone(),
                        zero.clone(),
                        zero,
                    ]
                } else {
                    vec![v[0].clone(), v[1].clone(), offer]
                }
            }
            TK::UnitOn(..) => self.expr_unit_on(e),
            TK::Count(..) => self.expr_count(e),
            TK::ListFn { .. } => self.expr_list_fn(e),
            TK::ListDraw { .. } => self.expr_list_draw(e),
            TK::MapKey { .. } => self.expr_map_key(e),
            TK::MapAll { .. } => self.expr_map_all(e),
            TK::CaseIs { .. } | TK::CaseField { .. } | TK::Has { .. } => self.expr_pattern_part(e),
            TK::RangeOf { .. } => self.expr_range(e),
            TK::InRange { .. } => self.expr_in_range(e),
            TK::RandomIn(_) => self.expr_random_in(e),
            TK::ListOf(items) => self.expr_list_of(e.ty, items),
            TK::Error => self.expr_leaf(e),
        }
    }

    /// The kinds with no expression inside: what they give is built here, out of
    /// [`Self::expr`]'s frame (call K).
    #[inline(never)]
    fn expr_leaf(&mut self, e: &TE) -> Vec<Operand> {
        match &e.kind {
            TK::Int(n) => vec![Operand::I64(*n)],
            TK::Float(b) => vec![Operand::F64(*b)],
            TK::Bool(b) => vec![Operand::I32(i32::from(*b))],
            TK::EnumCase(_, case) => vec![Operand::I32(i32::from(*case))],
            TK::Error => vec![],
            TK::DataRevision { kind } => {
                let r = self.temp(ValTy::I64);
                self.emit(Inst::Call {
                    callee: Callee::Func(format!("{}{kind}", crate::DATA_REVISION)),
                    args: vec![],
                    results: vec![r],
                });
                vec![Operand::Local(r)]
            }
            // `[]`: no rows yet.
            TK::EmptyList | TK::EmptyMap => vec![Operand::I32(0), Operand::I32(0)],
            TK::None => none_of(e.ty),
            _ => unreachable!("`expr_leaf` lowers the kinds with nothing inside"),
        }
    }

    /// A unique struct spent: worked out, and nothing kept of it [A6].
    #[inline(never)]
    fn expr_destroy(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Destroy(x) = &e.kind else {
            unreachable!("`expr_destroy` lowers its own kind")
        };
        self.expr(x);
        vec![]
    }

    /// A thing is its entity (handle and lasting id), then the unit that
    /// offers. A wide thing is its handle for the tick (what the engine's search
    /// calls it by, not the entity's), its offer, then its lasting form, whose
    /// first value is an entity's lasting id (the engine's `found-lasting::entity`):
    /// the entity is found again by that id, as a wide thing's own unit is
    /// called, or is gone.
    #[inline(never)]
    fn expr_thing_entity(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ThingEntity(thing) = &e.kind else {
            unreachable!("`expr_thing_entity` lowers its own kind")
        };
        let v = self.expr(thing);
        if !wide_things() {
            return v[..2].to_vec();
        }
        let id = self.temp(ValTy::I64);
        self.emit(Inst::Set(id, Expr::Op(v[2].clone())));
        let handle = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::VAR_FOUND.into()),
            args: vec![Operand::I64(task_rt::GONE), Operand::Local(id)],
            results: vec![handle],
        });
        vec![Operand::Local(handle), Operand::Local(id)]
    }

    /// The unit of a per-handle kind a thing is, or none [X5]: whether a wide
    /// thing's lasting form is a cell (bit 32 of its last value), then its offer and
    /// cell, a [`Ty::FoundHandle`]. A narrow thing is never one (a mod that asks has
    /// wide things).
    #[inline(never)]
    fn expr_thing_handle(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ThingHandle(thing) = &e.kind else {
            unreachable!("`expr_thing_handle` lowers its own kind")
        };
        let v = self.expr(thing);
        if !wide_things() {
            let mut none = vec![Operand::I32(0)];
            none.extend((0..5).map(|_| Operand::I64(0)));
            return none;
        }
        let top = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::ShrU, ValTy::I64, v[5].clone(), Operand::I64(32)),
        );
        let top = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, top));
        let cell = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::And, ValTy::I32, top, Operand::I32(1)),
        );
        let mut out = vec![cell];
        out.extend(v[1..6].iter().cloned());
        out
    }

    /// A list's count: a list is where it is and how many it holds.
    #[inline(never)]
    fn expr_count(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Count(list) = &e.kind else {
            unreachable!("`expr_count` lowers its own kind")
        };
        let v = self.list_operand(list);
        vec![self.set(
            ValTy::I64,
            Expr::Un(UnOp::ExtendU, ValTy::I32, v[1].clone()),
        )]
    }

    /// A range [T4]. Of ints: its first, its last (`b - 1` after `until`; none in
    /// it when `b` is the smallest int) and its step (below zero for `down_to`),
    /// a step written below 1 failing the run at the line. Of a float or
    /// quantity: its two ends, and whether the high one is in.
    fn expr_range(&mut self, e: &TE) -> Vec<Operand> {
        let TK::RangeOf {
            from,
            to,
            step,
            kind,
        } = &e.kind
        else {
            unreachable!("`expr_range` lowers its own kind")
        };
        let a = self.expr(from)[0].clone();
        let b = self.expr(to)[0].clone();
        let s = step.as_ref().map(|s| (self.expr(s)[0].clone(), s.range));
        if e.ty != Ty::range(Ty::Int) {
            let end_in = i32::from(*kind == RangeKind::To);
            return vec![a, b, Operand::I32(end_in)];
        }
        let size = match s {
            Some((x, at)) => {
                let below = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, x.clone(), Operand::I64(1)),
                );
                self.fault_if(
                    below,
                    "a range's step is above 0: count down with `down_to`".into(),
                    at,
                );
                x
            }
            None => Operand::I64(1),
        };
        match kind {
            RangeKind::To => vec![a, b, size],
            RangeKind::DownTo => {
                let down = self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), size),
                );
                vec![a, b, down]
            }
            RangeKind::Until => {
                // `a until MIN` holds nothing: first 1, last 0.
                let first = self.temp(ValTy::I64);
                let last = self.temp(ValTy::I64);
                let empty = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(i64::MIN)),
                );
                let before = self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Sub, ValTy::I64, b, Operand::I64(1)),
                );
                self.emit_if(
                    empty,
                    vec![
                        Inst::Set(first, Expr::Op(Operand::I64(1))),
                        Inst::Set(last, Expr::Op(Operand::I64(0))),
                    ],
                    vec![
                        Inst::Set(first, Expr::Op(a)),
                        Inst::Set(last, Expr::Op(before)),
                    ],
                );
                vec![Operand::Local(first), Operand::Local(last), size]
            }
        }
    }

    /// `x in r` [T4]. Ints: between its ends, and on its step from its first.
    /// Floats: from its low end to its high one, which is in or not.
    fn expr_in_range(&mut self, e: &TE) -> Vec<Operand> {
        let TK::InRange { value, range } = &e.kind else {
            unreachable!("`expr_in_range` lowers its own kind")
        };
        let x = self.expr(value)[0].clone();
        let r = self.expr(range);
        let bin = |me: &mut Self, op: BinOp, t: ValTy, a: Operand, b: Operand| {
            me.set(
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::RemU) {
                    t
                } else {
                    ValTy::I32
                },
                Expr::Bin(op, t, a, b),
            )
        };
        let out = self.temp(ValTy::I32);
        if range.ty != Ty::range(Ty::Int) {
            let low = bin(self, BinOp::LeS, ValTy::F64, r[0].clone(), x.clone());
            let below = bin(self, BinOp::LtS, ValTy::F64, x.clone(), r[1].clone());
            let at = bin(self, BinOp::Eq, ValTy::F64, x, r[1].clone());
            let at_in = bin(self, BinOp::And, ValTy::I32, at, r[2].clone());
            let high = bin(self, BinOp::Or, ValTy::I32, below, at_in);
            self.emit(Inst::Set(out, Expr::Bin(BinOp::And, ValTy::I32, low, high)));
            return vec![Operand::Local(out)];
        }
        let (first, last, step) = (r[0].clone(), r[1].clone(), r[2].clone());
        let up = bin(self, BinOp::GtS, ValTy::I64, step.clone(), Operand::I64(0));
        // Up: first <= x <= last, x - first a multiple of the step; down the
        // other way. The differences are taken as unsigned: they can't be below
        // zero once the ends hold, and can pass the largest int.
        self.out.push(Vec::new());
        let lo = bin(self, BinOp::LeS, ValTy::I64, first.clone(), x.clone());
        let hi = bin(self, BinOp::LeS, ValTy::I64, x.clone(), last.clone());
        let d = bin(self, BinOp::Sub, ValTy::I64, x.clone(), first.clone());
        let off = bin(self, BinOp::RemU, ValTy::I64, d, step.clone());
        let on = bin(self, BinOp::Eq, ValTy::I64, off, Operand::I64(0));
        let both = bin(self, BinOp::And, ValTy::I32, lo, hi);
        self.emit(Inst::Set(out, Expr::Bin(BinOp::And, ValTy::I32, both, on)));
        let when_up = self.out.pop().expect("up");
        self.out.push(Vec::new());
        let lo = bin(self, BinOp::LeS, ValTy::I64, last, x.clone());
        let hi = bin(self, BinOp::LeS, ValTy::I64, x.clone(), first.clone());
        let d = bin(self, BinOp::Sub, ValTy::I64, first, x);
        let size = bin(self, BinOp::Sub, ValTy::I64, Operand::I64(0), step);
        let off = bin(self, BinOp::RemU, ValTy::I64, d, size);
        let on = bin(self, BinOp::Eq, ValTy::I64, off, Operand::I64(0));
        let both = bin(self, BinOp::And, ValTy::I32, lo, hi);
        self.emit(Inst::Set(out, Expr::Bin(BinOp::And, ValTy::I32, both, on)));
        let when_down = self.out.pop().expect("down");
        self.emit_if(up, when_up, when_down);
        vec![Operand::Local(out)]
    }

    /// `random(in: r)` over a range that isn't two ints written in the call [T4],
    /// from the world's seed as every draw is. Ints: an empty range fails the run;
    /// a step of one draws between its ends; any other step draws how many steps
    /// from the first. Floats: a draw of 2^53 + 1 values (2^53 when the high end is
    /// out) scaled onto the range, and kept inside it.
    fn expr_random_in(&mut self, e: &TE) -> Vec<Operand> {
        let TK::RandomIn(range) = &e.kind else {
            unreachable!("`expr_random_in` lowers its own kind")
        };
        let r = self.expr(range);
        let site = patina_host::fnv1a(
            format!("{}@{}", self.body.qualified, e.range.start).as_bytes(),
            patina_host::FNV_OFFSET,
        );
        let draw = |me: &mut Self, lo: Operand, hi: Operand| {
            let out = me.temp(ValTy::I64);
            me.emit(Inst::HostOp {
                op: HostOp::new(host_ops::RANDOM, vec![Imm::Int(site)]),
                args: vec![lo, hi, Operand::Local(SELF_ID)],
                results: vec![out],
            });
            out
        };
        let empty_words = "`random(in:)` was given a range with nothing in it".to_string();
        if range.ty != Ty::range(Ty::Int) {
            let (lo, hi, end_in) = (r[0].clone(), r[1].clone(), r[2].clone());
            // Empty: `hi < lo`, or `lo == hi` with the high end out.
            let below = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::F64, hi.clone(), lo.clone()),
            );
            let same = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::F64, hi.clone(), lo.clone()),
            );
            let out_end = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, end_in.clone()));
            let same_out = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::And, ValTy::I32, same, out_end.clone()),
            );
            let empty = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Or, ValTy::I32, below, same_out),
            );
            self.fault_if(empty, empty_words, e.range);
            const ONE: i64 = 1 << 53;
            let ext = self.set(
                ValTy::I64,
                Expr::Un(UnOp::ExtendU, ValTy::I32, end_in.clone()),
            );
            let top = self.set(
                ValTy::I64,
                Expr::Bin(BinOp::Add, ValTy::I64, Operand::I64(ONE - 1), ext),
            );
            let k = draw(self, Operand::I64(0), top);
            let kf = self.set(
                ValTy::F64,
                Expr::Un(UnOp::I64ToF64, ValTy::I64, Operand::Local(k)),
            );
            let u = self.set(
                ValTy::F64,
                Expr::Bin(
                    BinOp::DivS,
                    ValTy::F64,
                    kf,
                    Operand::F64((ONE as f64).to_bits()),
                ),
            );
            let span = self.set(
                ValTy::F64,
                Expr::Bin(BinOp::Sub, ValTy::F64, hi.clone(), lo.clone()),
            );
            let scaled = self.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, span, u));
            let v = self.temp(ValTy::F64);
            self.emit(Inst::Set(
                v,
                Expr::Bin(BinOp::Add, ValTy::F64, lo.clone(), scaled),
            ));
            // Rounding may put it on the far side of an end: back inside.
            let past = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::F64, hi.clone(), Operand::Local(v)),
            );
            let at_out = {
                let at = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::F64, Operand::Local(v), hi.clone()),
                );
                self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, at, out_end))
            };
            let over = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, past, at_out));
            let back = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::F64, Operand::Local(v), lo.clone()),
            );
            let wrong = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, over, back));
            self.emit_if(wrong, vec![Inst::Set(v, Expr::Op(lo))], vec![]);
            return vec![Operand::Local(v)];
        }
        let (first, last, step) = (r[0].clone(), r[1].clone(), r[2].clone());
        let up = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GtS, ValTy::I64, step.clone(), Operand::I64(0)),
        );
        let (lo, hi, size) = (
            self.temp(ValTy::I64),
            self.temp(ValTy::I64),
            self.temp(ValTy::I64),
        );
        self.emit_if(
            up,
            vec![
                Inst::Set(lo, Expr::Op(first.clone())),
                Inst::Set(hi, Expr::Op(last.clone())),
                Inst::Set(size, Expr::Op(step.clone())),
            ],
            vec![
                Inst::Set(lo, Expr::Op(last)),
                Inst::Set(hi, Expr::Op(first.clone())),
                Inst::Set(
                    size,
                    Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), step.clone()),
                ),
            ],
        );
        let empty = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::LtS,
                ValTy::I64,
                Operand::Local(hi),
                Operand::Local(lo),
            ),
        );
        self.fault_if(empty, empty_words, e.range);
        let out = self.temp(ValTy::I64);
        let one = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, Operand::Local(size), Operand::I64(1)),
        );
        self.out.push(Vec::new());
        let v = draw(self, Operand::Local(lo), Operand::Local(hi));
        self.emit(Inst::Set(out, Expr::Op(Operand::Local(v))));
        let when_one = self.out.pop().expect("a step of one");
        self.out.push(Vec::new());
        let span = self.set(
            ValTy::I64,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I64,
                Operand::Local(hi),
                Operand::Local(lo),
            ),
        );
        let steps = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::DivU, ValTy::I64, span, Operand::Local(size)),
        );
        let k = draw(self, Operand::I64(0), steps);
        let moved = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Mul, ValTy::I64, Operand::Local(k), step),
        );
        self.emit(Inst::Set(
            out,
            Expr::Bin(BinOp::Add, ValTy::I64, first, moved),
        ));
        let when_more = self.out.pop().expect("a step of more");
        self.emit_if(one, when_one, when_more);
        vec![Operand::Local(out)]
    }

    /// What a nested pattern reads [C18]: whether a value is a case (its first
    /// value, the case's number), one value of a case (its cells, whichever case
    /// the value is), or whether an entity carries units (as `if let … with`
    /// tests it).
    fn expr_pattern_part(&mut self, e: &TE) -> Vec<Operand> {
        match &e.kind {
            TK::CaseIs { value, case } => {
                let v = self.expr(value);
                vec![self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Eq,
                        ValTy::I32,
                        v[0].clone(),
                        Operand::I32(i32::from(*case)),
                    ),
                )]
            }
            TK::CaseField { value, case, index } => {
                let v = self.expr(value);
                let Ty::Payload(p) = value.ty else {
                    return vec![];
                };
                let (start, _) = case_span(value.ty, usize::from(*case));
                let fields = &p.cases[usize::from(*case)].1;
                let at = start
                    + fields[..usize::from(*index)]
                        .iter()
                        .map(|(_, t)| flat(*t).len())
                        .sum::<usize>();
                let n = flat(fields[usize::from(*index)].1).len();
                v[at..at + n].to_vec()
            }
            TK::Has { value, with } => {
                let v = self.expr(value);
                let (ok, _) = self.let_some(value.ty, v, with);
                vec![ok]
            }
            _ => unreachable!("`expr_pattern_part` lowers its own kinds"),
        }
    }

    /// `random(from: list)`: the row at a drawn place, the item itself; a run whose
    /// list has no row there (an empty list) fails at the draw [rung 16].
    fn expr_list_draw(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ListDraw { list, index } = &e.kind else {
            unreachable!("`expr_list_draw` lowers its own kind")
        };
        let item = list.ty.item().unwrap_or(Ty::Error);
        let v = self.expr(list);
        let i = self.expr(index);
        if v.len() < 2 || i.is_empty() {
            return flat(item).into_iter().map(zero_of).collect();
        }
        let (inside, at) = self.list_place(i[0].clone(), v[1].clone());
        let outside = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, inside));
        // A fault traps, so past it the place is in the list.
        self.fault_if(
            outside,
            "the list has no item there: `random(from:)` draws from a list with items".into(),
            e.range,
        );
        let row = self.row_at(v[0].clone(), at, list_stride(item));
        self.load_row(item, row, 0)
    }

    /// What a list is asked [T3], written where it is asked: a loop over the list's
    /// rows with the closure's code as its body, and no function called through a
    /// table. A list is where it is and how many it holds; a row is an item's values
    /// side by side, eight bytes each, [`crate::ENTITY_BYTES`] from one to the next.
    fn expr_list_fn(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ListFn {
            kind,
            list,
            param,
            arg,
        } = &e.kind
        else {
            unreachable!("`expr_list_fn` lowers its own kind")
        };
        let v = self.expr(list);
        if v.len() < 2 {
            return vec![];
        }
        let item = list.ty.item().unwrap_or(Ty::Error);
        let tys = flat(item);
        let stride = list_stride(item) as i32;
        let row = |s: &mut Self, at: Operand| -> Vec<Operand> { s.load_row(item, at, 0) };
        let outer = self.bulk.take();
        self.bulk = self.bulk_read(*kind, item, *param, arg.as_deref(), &v);
        let out = self.expr_list_fn_in(e, &v, item, &tys, stride, row);
        self.bulk = outer;
        out
    }

    /// A list operation over entities whose closure only reads one var of one of
    /// the mod's units on its item (and constants, locals, its own vars),
    /// with every read made at once before it [lists-seams S7]: one call of
    /// [`crate::bulk_entry`] for the getter, its answer read where the closure
    /// reads the var. The meaning is the per-item reads': the closure changes
    /// nothing, so nothing writes between them; the run's frames go to the host
    /// first, as before a read on another entity.
    fn bulk_read(
        &mut self,
        kind: ListFn,
        item: Ty,
        param: Option<LocalId>,
        body: Option<&TE>,
        v: &[Operand],
    ) -> Option<Bulk> {
        let (Some(param), Some(body)) = (param, body) else {
            return None;
        };
        if !item.is_carrier()
            || !matches!(
                kind,
                ListFn::MaxBy
                    | ListFn::MinBy
                    | ListFn::Any
                    | ListFn::Filter
                    | ListFn::CountIf
                    | ListFn::SortBy
                    | ListFn::Map
            )
        {
            return None;
        }
        let mut getter: Option<(String, Ty)> = None;
        let mut plain = true;
        let stmts = [Stmt::Expr(body.clone())];
        patina_sema::thir::walk(&stmts, &mut |n| {
            let patina_sema::thir::Node::Expr(x) = n else {
                return true;
            };
            match &x.kind {
                TK::RemoteCall {
                    entity,
                    qualified,
                    args,
                    fails: None,
                    waits: None,
                    ..
                } if args.is_empty()
                    && qualified.ends_with("#get")
                    // The mod's own unit: a dependency's (`mod::Component`) is
                    // read through a call between mods, its part another mod's.
                    && !qualified.contains("::")
                    && matches!(entity.kind, TK::Local(l) if l == param) =>
                {
                    match &getter {
                        Some((g, _)) if g != qualified => plain = false,
                        _ => getter = Some((qualified.clone(), x.ty)),
                    }
                    false
                }
                TK::Int(_)
                | TK::Float(_)
                | TK::Bool(_)
                | TK::Str(_)
                | TK::EnumCase { .. }
                | TK::Local(_)
                | TK::Var(_)
                | TK::Setting(_)
                | TK::SelfEntity
                | TK::Binary { .. }
                | TK::Unary { .. }
                | TK::Field { .. }
                | TK::If { .. }
                | TK::ToInt { .. }
                | TK::Maths { .. }
                | TK::ToFloat { .. }
                | TK::Some { .. }
                | TK::None
                | TK::OptOr { .. } => true,
                _ => {
                    plain = false;
                    false
                }
            }
        });
        let (getter, ty) = getter.filter(|_| plain)?;
        self.emit(Inst::Call {
            callee: Callee::Func(crate::FLUSH_FRAMES.into()),
            args: vec![Operand::Local(CTX)],
            results: vec![],
        });
        let values = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::bulk_entry(&getter)),
            args: vec![v[0].clone(), v[1].clone()],
            results: vec![values],
        });
        Some(Bulk {
            param,
            getter,
            values,
            ty,
            item: None,
        })
    }

    /// The list operation's closure is on item `i` ([`Self::bulk_read`]).
    fn bulk_item(&mut self, i: Local) {
        if let Some(b) = &mut self.bulk {
            b.item = Some(i);
        }
    }

    /// A read the list operation's bulk read made already: its values for the
    /// item the closure is on.
    fn bulk_value(&mut self, e: &TE) -> Option<Vec<Operand>> {
        let TK::RemoteCall {
            entity, qualified, ..
        } = &e.kind
        else {
            return None;
        };
        let b = self.bulk.clone()?;
        let i = b.item?;
        if *qualified != b.getter || !matches!(entity.kind, TK::Local(l) if l == b.param) {
            return None;
        }
        // Each row: whether it was read, then the var's flat values.
        let width = 8 * (flat(b.ty).len() as u32 + 1);
        let at = self.row_at(Operand::Local(b.values), Operand::Local(i), width);
        Some(self.load_row(b.ty, at, 8))
    }

    fn expr_list_fn_in(
        &mut self,
        e: &TE,
        v: &[Operand],
        item: Ty,
        tys: &[ValTy],
        stride: i32,
        row: impl Fn(&mut Self, Operand) -> Vec<Operand>,
    ) -> Vec<Operand> {
        let tys = tys.to_vec();
        let TK::ListFn {
            kind,
            list: _,
            param,
            arg,
        } = &e.kind
        else {
            unreachable!("`expr_list_fn` lowers its own kind")
        };
        match kind {
            ListFn::First | ListFn::Last => {
                // none of an empty list; else the row at the start, or at the end.
                let some = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GtS, ValTy::I32, v[1].clone(), Operand::I32(0)),
                );
                let out: Vec<Local> = tys.iter().map(|t| self.temp(*t)).collect();
                for (o, t) in out.iter().zip(&tys) {
                    self.emit(Inst::Set(*o, Expr::Op(zero_of(*t))));
                }
                self.out.push(Vec::new());
                let at = if *kind == ListFn::First {
                    v[0].clone()
                } else {
                    let before = self.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Sub, ValTy::I32, v[1].clone(), Operand::I32(1)),
                    );
                    let off = self.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Mul, ValTy::I32, before, Operand::I32(stride)),
                    );
                    self.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Add, ValTy::I32, v[0].clone(), off),
                    )
                };
                let vals = row(self, at);
                for (o, val) in out.iter().zip(vals) {
                    self.emit(Inst::Set(*o, Expr::Op(val)));
                }
                let then = self.out.pop().expect("the branch");
                self.emit_if(some.clone(), then, vec![]);
                self.found_or_none(item, some, out)
            }
            ListFn::Contains => {
                // The value once, then each item against it with `==`: the first
                // that is the same ends it.
                let Some(of) = arg else { return vec![] };
                let x = self.expr(of);
                let (at, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                self.emit(Inst::Set(at, Expr::Op(v[0].clone())));
                self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
                let found = self.temp(ValTy::I32);
                self.emit(Inst::Set(found, Expr::Op(Operand::I32(0))));
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), v[1].clone()),
                );
                self.emit(Inst::BrIf(done, 1));
                let vals = row(self, Operand::Local(at));
                let same = self.binary_values(TB::Eq, item, of.ty, vals, x, e.range);
                let Some(same) = same.first().cloned() else {
                    self.loop_end();
                    return vec![];
                };
                self.emit(Inst::Set(found, Expr::Op(same)));
                self.emit(Inst::BrIf(Operand::Local(found), 1));
                self.emit(Inst::Set(
                    at,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(at),
                        Operand::I32(stride),
                    ),
                ));
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
                ));
                self.loop_end();
                vec![Operand::Local(found)]
            }
            ListFn::Others => {
                // The row of the entity left out, if it is there: the rows after it
                // move down one, and the list is one shorter.
                let Some(of) = arg else { return v.to_vec() };
                let who = self.expr(of);
                let (at, n, i) = (
                    self.temp(ValTy::I32),
                    self.temp(ValTy::I32),
                    self.temp(ValTy::I32),
                );
                self.emit(Inst::Set(at, Expr::Op(v[0].clone())));
                self.emit(Inst::Set(n, Expr::Op(v[1].clone())));
                self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), Operand::Local(n)),
                );
                self.emit(Inst::BrIf(done, 1));
                let handle = self.set(
                    ValTy::I64,
                    Expr::Load {
                        ty: MemTy::I64,
                        addr: Operand::Local(at),
                        offset: 0,
                    },
                );
                let same = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, handle, who[0].clone()),
                );
                self.out.push(Vec::new());
                let after = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Sub, ValTy::I32, Operand::Local(n), Operand::Local(i)),
                );
                let after = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Sub, ValTy::I32, after, Operand::I32(1)),
                );
                let bytes = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Mul, ValTy::I32, after, Operand::I32(stride)),
                );
                let next = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(at),
                        Operand::I32(stride),
                    ),
                );
                self.emit(Inst::Copy {
                    dst: Operand::Local(at),
                    src: next,
                    len: bytes,
                });
                self.emit(Inst::Set(
                    n,
                    Expr::Bin(BinOp::Sub, ValTy::I32, Operand::Local(n), Operand::I32(1)),
                ));
                // Out of the `if`, the loop and the block around it.
                self.emit(Inst::Br(2));
                let found = self.out.pop().expect("the branch");
                self.emit_if(same, found, vec![]);
                self.emit(Inst::Set(
                    at,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(at),
                        Operand::I32(stride),
                    ),
                ));
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
                ));
                self.loop_end();
                vec![v[0].clone(), Operand::Local(n)]
            }
            ListFn::Map => {
                // One row out for each row in, what the closure gives [lang-core-2].
                let (Some(param), Some(body)) = (param, arg) else {
                    return vec![];
                };
                let out_item = e.ty.item().unwrap_or(Ty::Error);
                let out_stride = list_stride(out_item);
                let bytes = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Mul,
                        ValTy::I32,
                        v[1].clone(),
                        Operand::I32(out_stride as i32),
                    ),
                );
                let made = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::runtime::ALLOC.into()),
                    args: vec![bytes, Operand::I32(8)],
                    results: vec![made],
                });
                let (at, to, i) = (
                    self.temp(ValTy::I32),
                    self.temp(ValTy::I32),
                    self.temp(ValTy::I32),
                );
                self.emit(Inst::Set(at, Expr::Op(v[0].clone())));
                self.emit(Inst::Set(to, Expr::Op(Operand::Local(made))));
                self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), v[1].clone()),
                );
                self.emit(Inst::BrIf(done, 1));
                let vals = row(self, Operand::Local(at));
                self.bind(*param, vals);
                self.bulk_item(i);
                let got = self.expr(body);
                self.store_row(out_item, Operand::Local(to), 0, got);
                for (x, by) in [(at, stride), (to, out_stride as i32)] {
                    self.emit(Inst::Set(
                        x,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(x), Operand::I32(by)),
                    ));
                }
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
                ));
                self.loop_end();
                vec![Operand::Local(made), v[1].clone()]
            }
            ListFn::SortBy => {
                // Each item's key once, then the items' numbers in the keys' order,
                // then the rows in that order [lang-core-2].
                let (Some(param), Some(body)) = (param, arg) else {
                    return vec![];
                };
                let sort = if body.ty == Ty::Str {
                    crate::lists::SORT_TEXT
                } else if body.ty.is_floating() {
                    crate::lists::SORT_FLOAT
                } else {
                    crate::lists::SORT_INT
                };
                let alloc = |s: &mut Self, each: i32| -> Local {
                    let bytes = s.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Mul, ValTy::I32, v[1].clone(), Operand::I32(each)),
                    );
                    let at = s.temp(ValTy::I32);
                    s.emit(Inst::Call {
                        callee: Callee::Func(crate::runtime::ALLOC.into()),
                        args: vec![bytes, Operand::I32(8)],
                        results: vec![at],
                    });
                    at
                };
                let keys = alloc(self, 8);
                let order = alloc(self, 4);
                let spare = alloc(self, 4);
                let (at, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                self.emit(Inst::Set(at, Expr::Op(v[0].clone())));
                self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), v[1].clone()),
                );
                self.emit(Inst::BrIf(done, 1));
                let vals = row(self, Operand::Local(at));
                self.bind(*param, vals);
                self.bulk_item(i);
                let key = self.expr(body);
                let key_at = self.row_at(Operand::Local(keys), Operand::Local(i), 8);
                match key.as_slice() {
                    [p, n] => {
                        self.emit(Inst::Store {
                            ty: MemTy::I32,
                            addr: key_at.clone(),
                            offset: 0,
                            value: p.clone(),
                        });
                        self.emit(Inst::Store {
                            ty: MemTy::I32,
                            addr: key_at,
                            offset: 4,
                            value: n.clone(),
                        });
                    }
                    [k] => self.emit(Inst::Store {
                        ty: if body.ty.is_floating() {
                            MemTy::F64
                        } else {
                            MemTy::I64
                        },
                        addr: key_at,
                        offset: 0,
                        value: k.clone(),
                    }),
                    _ => {}
                }
                let number_at = self.row_at(Operand::Local(order), Operand::Local(i), 4);
                self.emit(Inst::Store {
                    ty: MemTy::I32,
                    addr: number_at,
                    offset: 0,
                    value: Operand::Local(i),
                });
                self.emit(Inst::Set(
                    at,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(at),
                        Operand::I32(stride),
                    ),
                ));
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
                ));
                self.loop_end();
                let sorted = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(sort.into()),
                    args: vec![
                        Operand::Local(keys),
                        Operand::Local(order),
                        Operand::Local(spare),
                        v[1].clone(),
                    ],
                    results: vec![sorted],
                });
                let made = alloc(self, stride);
                self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), v[1].clone()),
                );
                self.emit(Inst::BrIf(done, 1));
                let number_at = self.row_at(Operand::Local(sorted), Operand::Local(i), 4);
                let number = self.set(
                    ValTy::I32,
                    Expr::Load {
                        ty: MemTy::I32,
                        addr: number_at,
                        offset: 0,
                    },
                );
                let from = self.row_at(v[0].clone(), number, stride as u32);
                let to = self.row_at(Operand::Local(made), Operand::Local(i), stride as u32);
                self.emit(Inst::Copy {
                    dst: to,
                    src: from,
                    len: Operand::I32(stride),
                });
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
                ));
                self.loop_end();
                vec![Operand::Local(made), v[1].clone()]
            }
            ListFn::MaxBy | ListFn::MinBy | ListFn::Any | ListFn::Filter | ListFn::CountIf => {
                let (Some(param), Some(body)) = (param, arg) else {
                    return vec![];
                };
                let (at, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                self.emit(Inst::Set(at, Expr::Op(v[0].clone())));
                self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
                // What the loop keeps: whether an item was taken, and which.
                let found = self.temp(ValTy::I32);
                self.emit(Inst::Set(found, Expr::Op(Operand::I32(0))));
                let floating = body.ty.is_floating();
                let key_ty = if floating { ValTy::F64 } else { ValTy::I64 };
                let by = matches!(kind, ListFn::MaxBy | ListFn::MinBy);
                let best_key = self.temp(key_ty);
                let best: Vec<Local> = if by {
                    tys.iter().map(|t| self.temp(*t)).collect()
                } else {
                    Vec::new()
                };
                for (o, t) in best.iter().zip(&tys) {
                    self.emit(Inst::Set(*o, Expr::Op(zero_of(*t))));
                }
                // `filter` writes the rows it keeps into a list of its own, which is
                // never longer than the one it reads.
                let kept = self.temp(ValTy::I32);
                if *kind == ListFn::Filter {
                    let bytes = self.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Mul, ValTy::I32, v[1].clone(), Operand::I32(stride)),
                    );
                    self.emit(Inst::Call {
                        callee: Callee::Func(crate::runtime::ALLOC.into()),
                        args: vec![bytes, Operand::I32(8)],
                        results: vec![kept],
                    });
                }
                let to = self.temp(ValTy::I32);
                self.emit(Inst::Set(to, Expr::Op(Operand::Local(kept))));
                // block { loop { if i >= n { leave } item; key; …; next; again } }
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), v[1].clone()),
                );
                self.emit(Inst::BrIf(done, 1));
                let vals = row(self, Operand::Local(at));
                self.bind(*param, vals.clone());
                self.bulk_item(i);
                let key = self.expr(body);
                let Some(key) = key.first().cloned() else {
                    self.loop_end();
                    return vec![];
                };
                match kind {
                    ListFn::Any => {
                        // The first yes ends it.
                        self.emit(Inst::Set(found, Expr::Op(key)));
                        self.emit(Inst::BrIf(Operand::Local(found), 1));
                    }
                    // `count(test)`: one more for each yes [T3].
                    ListFn::CountIf => {
                        let more = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(found), key),
                        );
                        self.emit(Inst::Set(found, Expr::Op(more)));
                    }
                    ListFn::Filter => {
                        self.out.push(Vec::new());
                        self.emit(Inst::Copy {
                            dst: Operand::Local(to),
                            src: Operand::Local(at),
                            len: Operand::I32(stride),
                        });
                        self.emit(Inst::Set(
                            to,
                            Expr::Bin(
                                BinOp::Add,
                                ValTy::I32,
                                Operand::Local(to),
                                Operand::I32(stride),
                            ),
                        ));
                        self.emit(Inst::Set(
                            found,
                            Expr::Bin(
                                BinOp::Add,
                                ValTy::I32,
                                Operand::Local(found),
                                Operand::I32(1),
                            ),
                        ));
                        let keep = self.out.pop().expect("the branch");
                        self.emit_if(key, keep, vec![]);
                    }
                    _ => {
                        // Better than the best so far: the first item, or a key
                        // past it. The earlier of two alike stays. A key that is
                        // not a number is past nothing, and is never first.
                        let past = if *kind == ListFn::MaxBy {
                            BinOp::GtS
                        } else {
                            BinOp::LtS
                        };
                        let beats = self.set(
                            ValTy::I32,
                            Expr::Bin(past, key_ty, key.clone(), Operand::Local(best_key)),
                        );
                        let none = self.set(
                            ValTy::I32,
                            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(found)),
                        );
                        let mut better =
                            self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, none, beats));
                        if floating {
                            let number = self.set(
                                ValTy::I32,
                                Expr::Bin(BinOp::Eq, ValTy::F64, key.clone(), key.clone()),
                            );
                            better = self.set(
                                ValTy::I32,
                                Expr::Bin(BinOp::And, ValTy::I32, better, number),
                            );
                        }
                        let mut take = vec![
                            Inst::Set(best_key, Expr::Op(key)),
                            Inst::Set(found, Expr::Op(Operand::I32(1))),
                        ];
                        for (o, val) in best.iter().zip(vals) {
                            take.push(Inst::Set(*o, Expr::Op(val)));
                        }
                        self.emit_if(better, take, vec![]);
                    }
                }
                self.emit(Inst::Set(
                    at,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(at),
                        Operand::I32(stride),
                    ),
                ));
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
                ));
                self.loop_end();
                match kind {
                    ListFn::Any => vec![Operand::Local(found)],
                    ListFn::CountIf => vec![self.set(
                        ValTy::I64,
                        Expr::Un(UnOp::ExtendU, ValTy::I32, Operand::Local(found)),
                    )],
                    ListFn::Filter => vec![Operand::Local(kept), Operand::Local(found)],
                    _ => self.found_or_none(item, Operand::Local(found), best),
                }
            }
        }
    }

    /// `world.all(…)`: the host backend's entry for what is looked for, with the
    /// region when there is one. It gives where the list is and how many it holds.
    fn expr_query(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Query { of, region } = &e.kind else {
            unreachable!("`expr_query` lowers its own kind")
        };
        let callee = match of {
            QueryOf::Trait(t) => crate::query_trait_entry(&self.names.traits[*t as usize]),
            QueryOf::Unit(c) => crate::query_unit_entry(&self.names.units[*c as usize]),
        };
        let args = match region {
            Some((within, of)) => {
                let mut args = vec![Operand::I32(1)];
                args.extend(self.expr(within));
                args.extend(self.expr(of));
                args
            }
            None => {
                let zero = Operand::F64(0f64.to_bits());
                vec![
                    Operand::I32(0),
                    zero.clone(),
                    zero.clone(),
                    zero.clone(),
                    zero,
                ]
            }
        };
        let (at, n) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Call {
            callee: Callee::Func(callee),
            args,
            results: vec![at, n],
        });
        vec![Operand::Local(at), Operand::Local(n)]
    }

    /// A function a trait promises, on a thing that offers it: the host backend's
    /// entry for the function, which finds whose code runs. The thing may be on
    /// this run's own entity, or its code may come back to it: as for any call on
    /// another entity, the run's frames go to the host first and are read again
    /// after ([`Self::expr_remote_call`]).
    /// `if mod name { … }`'s condition: asked of the engine, which answers for the
    /// load [crossmod-1 O, the engine's E2]. Its own function, as every arm of
    /// [`Self::expr`] with locals is: the dispatcher's frame is on the stack once per
    /// level of nesting.
    fn expr_mod_loaded(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ModLoaded(id) = &e.kind else {
            unreachable!("expr_mod_loaded on {:?}", e.kind)
        };
        let (d, n) = self.words(id);
        let loaded = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::MOD_LOADED.into()),
            args: vec![d, n],
            results: vec![loaded],
        });
        vec![Operand::Local(loaded)]
    }

    /// `entity.Trait?`: the engine's answer for one entity, whether it has one, then
    /// the thing [crossmod-1 T, the engine's E6].
    fn expr_thing_on(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ThingOn(entity, t) = &e.kind else {
            unreachable!("expr_thing_on on {:?}", e.kind)
        };
        let v = self.expr(entity);
        // A player's body is its entity: its handle after its peer and id.
        let handle = if entity.ty.is_narrowed() {
            v[3].clone()
        } else {
            v[0].clone()
        };
        let found = self.temp(ValTy::I32);
        let thing: Vec<Local> = flat(Ty::Thing(*t))
            .into_iter()
            .map(|ty| self.temp(ty))
            .collect();
        let mut results = vec![found];
        results.extend(thing.iter().copied());
        self.emit(Inst::Call {
            callee: Callee::Func(crate::thing_on_entry(*t)),
            args: vec![handle],
            results,
        });
        let vals: Vec<Operand> = thing.into_iter().map(Operand::Local).collect();
        if Ty::Thing(*t).has_niche() {
            vals
        } else {
            let mut out = vec![Operand::Local(found)];
            out.extend(vals);
            out
        }
    }

    /// `player.CoinPurse?` [C2]: whether the entity carries the unit, then the
    /// entity (its handle and lasting id), as an `if let … with` asks it.
    #[inline(never)]
    fn expr_unit_on(&mut self, e: &TE) -> Vec<Operand> {
        let TK::UnitOn(entity, unit) = &e.kind else {
            unreachable!("expr_component_on on {:?}", e.kind)
        };
        let v = self.expr(entity);
        let handle = v.first().cloned().unwrap_or(Operand::I64(0));
        let has = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(has_unit_entry(unit)),
            args: vec![handle],
            results: vec![has],
        });
        let mut out = vec![Operand::Local(has)];
        out.extend(v);
        out
    }

    fn expr_trait_call(&mut self, e: &TE) -> Vec<Operand> {
        let TK::TraitCall {
            thing,
            name,
            args,
            fails,
            ..
        } = &e.kind
        else {
            unreachable!("`expr_trait_call` lowers its own kind")
        };
        if let Ty::Trait(t) = thing.ty {
            return self.expr_trait_value_call(e, t);
        }
        // On the item run's own stack (`item.Glowing?.glow()`), which is carried
        // as nothing: through the host, by the stack's place [items-1, R12.5].
        if matches!(thing.ty, Ty::Host(h) if h.repr.name().is_none()) {
            return self.expr_own_handle_trait_call(e);
        }
        // A call that can fail and its arguments are one nested run, as a remote
        // call's are [A2; crossmod-1].
        let opened = (fails.is_some() && (self.works(thing) || args.iter().any(|a| self.works(a))))
            .then(|| self.open_nested(true));
        let mut flat_args = self.expr(thing);
        for a in args {
            flat_args.extend(self.expr(a));
        }
        let guarded = self.frames_guard(
            crate::trait_guard(name),
            vec![
                Operand::Local(SELF_HANDLE),
                flat_args[0].clone(),
                flat_args[2].clone(),
            ],
        );
        let out = self.call_fn_in(
            Callee::Func(crate::trait_entry(name)),
            flat_args,
            e.ty,
            *fails,
            false,
            opened,
        );
        self.frames_unguard(guarded);
        if let Some(saved) = opened {
            self.restore_if_failed(&out, saved);
        }
        out
    }

    /// `item.Glowing?.glow(…)`: the trait's function on the item run's own stack,
    /// through the host ([`crate::own_handle_trait_entry`]), which calls the one item
    /// unit of its kind that offers it and does nothing when none does
    /// [items-1, R12.5]. It gives nothing and can't fail (P0908).
    #[inline(never)]
    fn expr_own_handle_trait_call(&mut self, e: &TE) -> Vec<Operand> {
        let TK::TraitCall { name, args, .. } = &e.kind else {
            unreachable!("`expr_own_handle_trait_call` lowers a trait call")
        };
        let mut flat_args = Vec::new();
        for a in args {
            flat_args.extend(self.expr(a));
        }
        self.call_fn_in(
            Callee::Func(crate::own_handle_trait_entry(name)),
            flat_args,
            e.ty,
            None,
            false,
            None,
        )
    }

    /// A call through a trait on a struct a data record holds (`task.kind.counts(…)`):
    /// the struct named in the value is one of the mod's offering the trait; its
    /// fields are decoded from the value's bytes (`patina.data.decode.<Struct>`)
    /// and its own function is called, the value as `self` [Q2; rung 13]. Another
    /// mod's struct, keyed `<namespace>::<Name>`, is called through the host
    /// ([`crate::DATA_CALL_STRUCT`]); a bare name the mod doesn't know fails the run
    /// in words.
    fn expr_trait_value_call(&mut self, e: &TE, t: u16) -> Vec<Operand> {
        let TK::TraitCall {
            thing,
            method,
            args,
            forward,
            fails,
            ..
        } = &e.kind
        else {
            unreachable!("`expr_trait_value_call` lowers a trait call")
        };
        // A struct's function changes nothing a failed call would undo; what its
        // arguments did is undone with it, as a remote call's are [A2; crossmod-1].
        let opened = (fails.is_some() && (self.works(thing) || args.iter().any(|a| self.works(a))))
            .then(|| self.open_nested(true));
        let v = self.expr(thing);
        let held: Vec<Local> = v
            .into_iter()
            .map(|x| {
                let l = self.temp(ValTy::I32);
                self.emit(Inst::Set(l, Expr::Op(x)));
                l
            })
            .collect();
        let mut arg_vals = Vec::new();
        for a in args {
            let tys = flat(a.ty);
            for (x, ty) in self.expr(a).into_iter().zip(tys) {
                let l = self.temp(ty);
                self.emit(Inst::Set(l, Expr::Op(x)));
                arg_vals.push(Operand::Local(l));
            }
        }
        let outs: Vec<Local> = flat_result(e.ty, *fails)
            .into_iter()
            .map(|t| self.temp(t))
            .collect();
        // Its struct's place among the trait's offering structs, and that struct's
        // cells: a value a kept data row holds is decoded already (its length cell
        // `-(offer + 1)`, its bytes cell the cells); one in bytes is worked out once
        // ([`crate::DATA_OFFER`]).
        let (offer, cells) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        let decoded = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::LtS,
                ValTy::I32,
                Operand::Local(held[3]),
                Operand::I32(0),
            ),
        );
        self.out.push(Vec::new());
        self.emit(Inst::Set(
            offer,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::I32(-1),
                Operand::Local(held[3]),
            ),
        ));
        self.emit(Inst::Set(cells, Expr::Op(Operand::Local(held[2]))));
        let given = self.out.pop().expect("the branch");
        self.out.push(Vec::new());
        self.emit(Inst::Call {
            callee: Callee::Func(format!("{}{t}", crate::DATA_OFFER)),
            args: held.iter().map(|l| Operand::Local(*l)).collect(),
            results: vec![offer, cells],
        });
        let worked_out = self.out.pop().expect("the branch");
        self.emit_if(decoded, given, worked_out);
        let taken = self.temp(ValTy::I32);
        self.emit(Inst::Set(taken, Expr::Op(Operand::I32(0))));
        let fname = self.names.trait_fns[t as usize][*method].clone();
        // A forward's call goes to the trait's mod, never to the struct's own
        // function, which is the forward [stage 39].
        let offers = match forward {
            true => Vec::new(),
            false => self.names.trait_offers[t as usize].clone(),
        };
        for (i, (sname, sty)) in offers.into_iter().enumerate() {
            let eq = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(offer),
                    Operand::I32(i as i32),
                ),
            );
            self.out.push(Vec::new());
            let mut call_args = vec![
                Operand::Local(CTX),
                Operand::Local(SELF_HANDLE),
                Operand::Local(SELF_ID),
            ];
            for (k, vt) in flat(sty).into_iter().enumerate() {
                let (mt, rt) = cell_of(vt);
                let x = self.set(
                    rt,
                    Expr::Load {
                        ty: mt,
                        addr: Operand::Local(cells),
                        offset: (8 * k) as u32,
                    },
                );
                call_args.push(x);
            }
            call_args.extend(arg_vals.iter().cloned());
            self.emit(Inst::Call {
                callee: Callee::Func(format!("{sname}.{fname}")),
                args: call_args,
                results: outs.clone(),
            });
            self.emit(Inst::Set(taken, Expr::Op(Operand::I32(1))));
            let body = self.out.pop().expect("the branch");
            self.emit_if(eq, body, vec![]);
        }
        // None of the mod's: another mod's struct, keyed by its namespace, goes to
        // that mod through the host ([`crate::DATA_CALL_STRUCT`]); a bare name the
        // mod doesn't know fails there.
        let missing = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(taken)),
        );
        self.out.push(Vec::new());
        let mut call_args: Vec<Operand> = held.iter().map(|l| Operand::Local(*l)).collect();
        call_args.extend(arg_vals.iter().cloned());
        self.emit(Inst::Call {
            callee: Callee::Func(format!("{}{t}.{method}", crate::DATA_CALL_STRUCT)),
            args: call_args,
            results: outs.clone(),
        });
        let elsewhere = self.out.pop().expect("the branch");
        self.emit_if(missing, elsewhere, vec![]);
        let outs: Vec<Operand> = outs.into_iter().map(Operand::Local).collect();
        if let Some(saved) = opened {
            let ok = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I32, outs[0].clone(), Operand::I32(-1)),
            );
            self.emit(Inst::RunEnd { ok });
            self.restore_if_failed(&outs, saved);
        }
        outs
    }

    /// What a `match` chooses its arm by, and the values its arms may take, from
    /// the value matched on: a call that can fail (its status, then its success),
    /// an enum (its case, then its cases' values), or an entity (0 when it is a
    /// player's body, then that player).
    /// [`Self::match_subject`] for these arms: over an entity whose arms take it
    /// by what it carries and none as a player, nothing asks whose body it is
    /// [C18].
    fn match_subject_of(
        &mut self,
        ty: Ty,
        v: Vec<Operand>,
        arms: &[patina_sema::thir::Arm],
        optional: bool,
        failing: bool,
    ) -> (Operand, Vec<Operand>) {
        // A call that can fail: its status chooses, and its success follows,
        // whatever the success is. (An `Entity` success was taken for an entity
        // matched as a player, and its status asked whose body it was.)
        if failing {
            return (v[0].clone(), v[1..].to_vec());
        }
        // A value that may be none: what is inside chooses, and none is
        // [`NONE_ARM`] [dec:235].
        if let (true, Ty::Opt(inner)) = (optional, ty) {
            let there = self.is_some(ty, &v);
            let inside = self.unwrap_opt(ty, v);
            let (chosen, rest) = self.match_subject_of(*inner, inside, arms, false, false);
            // An int's or a string's own value isn't a selector: only none is told
            // apart from the rest.
            let chosen = match *inner {
                Ty::Int | Ty::Str | Ty::Text => Operand::I32(0),
                _ => chosen,
            };
            let sel = self.temp(ValTy::I32);
            self.emit_if(
                there,
                vec![Inst::Set(sel, Expr::Op(chosen))],
                vec![Inst::Set(sel, Expr::Op(Operand::I32(NONE_ARM)))],
            );
            return (Operand::Local(sel), rest);
        }
        if ty.is_carrier()
            && !arms.iter().any(|a| matches!(a.pat, Pat::Narrowed(_)))
            && arms.iter().any(|a| matches!(a.pat, Pat::Bind(_)))
        {
            return (Operand::I32(1), v);
        }
        self.match_subject(ty, v)
    }

    fn match_subject(&mut self, ty: Ty, v: Vec<Operand>) -> (Operand, Vec<Operand>) {
        if !ty.is_carrier() {
            return (v[0].clone(), v[1..].to_vec());
        }
        let found = self.temp(ValTy::I32);
        let player = [
            self.temp(ValTy::I64),
            self.temp(ValTy::I64),
            self.temp(ValTy::I64),
        ];
        // The host's test of whether it is the narrowed handle's (Manifold's: a
        // player's body); a host with none never narrows.
        match &self.names.narrow {
            Some(test) => self.emit(Inst::Call {
                callee: Callee::Func(test.clone()),
                args: vec![v[0].clone()],
                results: vec![found, player[0], player[1], player[2]],
            }),
            None => {
                self.emit(Inst::Set(found, Expr::Op(Operand::I32(0))));
                for p in player {
                    self.emit(Inst::Set(p, Expr::Op(Operand::I64(0))));
                }
            }
        }
        let sel = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(found)),
        );
        // A player is its peer and id, then its body: the entity itself.
        let mut rest: Vec<Operand> = player.iter().map(|l| Operand::Local(*l)).collect();
        rest.extend(v);
        (sel, rest)
    }

    /// The names an arm's pattern gives values to, set from the values the match's
    /// arms may take ([`Self::match_subject`]): `ok` for a success or a player,
    /// `carried` for a case's values, `cases` being the enum whose case it is.
    fn match_binds(&mut self, pat: &Pat, (cases, ok, carried, whole): &ArmValues) {
        let cases = *cases;
        match pat {
            Pat::Ok(Some(id)) | Pat::Narrowed(Some(id)) => self.bind(*id, ok.to_vec()),
            // The whole value matched on [C18].
            Pat::Bind(Some(id)) => self.bind(*id, whole.to_vec()),
            Pat::CaseOf { case, binds } => {
                let Ty::Payload(p) = cases else { return };
                // `carried` starts after the case's number, where `case_span`
                // counts from before it.
                let (start, _) = case_span(cases, usize::from(*case));
                let mut at = start - 1;
                for (bind, (_, ty)) in binds.iter().zip(&p.cases[usize::from(*case)].1) {
                    let n = flat(*ty).len();
                    if let Some(id) = bind {
                        self.bind(*id, carried[at..at + n].to_vec());
                    }
                    at += n;
                }
            }
            Pat::Ok(None)
            | Pat::Narrowed(None)
            | Pat::Bind(None)
            | Pat::Case(_)
            | Pat::None
            | Pat::Else => {}
        }
    }

    /// What a `match`'s arms take their values from (`rest`, after the status or
    /// case): a call that fails with values gives its success to a success arm and
    /// what its failure carries to a case's arm [A3]; anything else gives both the
    /// same. The enum whose cases the arms name, then the two.
    fn arm_values(scrutinee: &TE, rest: &[Operand], whole: &[Operand]) -> ArmValues {
        let fails = match &scrutinee.kind {
            TK::Call { fails, .. } | TK::RemoteCall { fails, .. } | TK::TraitCall { fails, .. } => {
                *fails
            }
            _ => None,
        };
        match fails {
            Some(p @ Ty::Payload(_)) => {
                let n = flat(scrutinee.ty).len();
                (p, rest[..n].to_vec(), rest[n..].to_vec(), whole.to_vec())
            }
            _ => (
                match scrutinee.ty {
                    Ty::Opt(inner) if Self::optional_subject(scrutinee) => *inner,
                    ty => ty,
                },
                rest.to_vec(),
                rest.to_vec(),
                whole.to_vec(),
            ),
        }
    }

    /// A `match` over a call that can fail, whose status chooses the arm [A1]: a
    /// call of the mod's, of another mod's, or of the host's.
    fn failing_subject(&self, scrutinee: &TE) -> bool {
        match &scrutinee.kind {
            TK::Call { fails, .. } | TK::RemoteCall { fails, .. } | TK::TraitCall { fails, .. } => {
                fails.is_some()
            }
            TK::HostCall { binding, .. } => self.names.fails_of(*binding).is_some(),
            _ => false,
        }
    }

    /// What `wait world.fill(…)` fails with, when `e` is one [world-fill].
    fn fill_fails(&self, e: &TE) -> Option<Ty> {
        let TK::Wait(w) = &e.kind else { return None };
        let WaitKind::Job(call) = &w.kind else {
            return None;
        };
        match &call.kind {
            TK::HostCall { binding, .. } => self.names.fails_of(*binding),
            _ => None,
        }
    }

    /// A `match` over a value that may be none, not over a call that can fail
    /// (whose success may be a `T?`) [dec:235].
    fn optional_subject(scrutinee: &TE) -> bool {
        let fails = matches!(
            &scrutinee.kind,
            TK::Call { fails: Some(_), .. }
                | TK::RemoteCall { fails: Some(_), .. }
                | TK::TraitCall { fails: Some(_), .. }
        );
        !fails && matches!(scrutinee.ty, Ty::Opt(_))
    }

    /// The value a name arm is given: what is inside a `T?` matched on, the value
    /// itself otherwise.
    fn inside(&mut self, scrutinee: &TE, v: Vec<Operand>) -> Vec<Operand> {
        if Self::optional_subject(scrutinee) {
            self.unwrap_opt(scrutinee.ty, v)
        } else {
            v
        }
    }

    fn expr_old_field(&mut self, e: &TE) -> Vec<Operand> {
        let TK::OldField(name) = &e.kind else {
            unreachable!("`expr_old_field` lowers its own kind")
        };
        let inner = e.ty.inner().unwrap_or(e.ty);
        let mut tys = vec![ValTy::I32];
        tys.extend(flat(inner));
        let outs: Vec<Local> = tys.iter().map(|t| self.temp(*t)).collect();
        self.emit(Inst::Call {
            callee: Callee::Func(upgrade_old(self.unit, name)),
            args: vec![],
            results: outs.clone(),
        });
        // A `T?` carried as a `T` (an enum's case, whose none is -1): the value when
        // the older copy had it, else none [O5; versioning-2].
        if inner.has_niche() {
            let missing = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(outs[0])),
            );
            let vals: Vec<Local> = outs[1..].to_vec();
            let none: Vec<Inst> = vals
                .iter()
                .zip(none_of(e.ty))
                .map(|(v, n)| Inst::Set(*v, Expr::Op(n)))
                .collect();
            self.emit_if(missing, none, Vec::new());
            return vals.into_iter().map(Operand::Local).collect();
        }
        outs.into_iter().map(Operand::Local).collect()
    }

    fn expr_some(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Some(x) = &e.kind else {
            unreachable!("`expr_some` lowers its own kind")
        };
        let mut v = vec![Operand::I32(1)];
        v.extend(self.expr(x));
        v
    }

    fn expr_there(&mut self, e: &TE) -> Vec<Operand> {
        let TK::There(x) = &e.kind else {
            unreachable!("`expr_there` lowers its own kind")
        };
        let v = self.expr(x);
        self.unwrap_opt(x.ty, v)
    }

    fn expr_opt_or(&mut self, e: &TE) -> Vec<Operand> {
        let TK::OptOr { value, .. } = &e.kind else {
            unreachable!("`expr_opt_or` lowers its own kind")
        };
        let v = self.expr(value);
        self.opt_or_given(e, v)
    }

    /// [`Self::expr_opt_or`] on the value's operands `v`, already worked out (a
    /// wait's, by its site).
    fn opt_or_given(&mut self, e: &TE, v: Vec<Operand>) -> Vec<Operand> {
        let TK::OptOr { value, default } = &e.kind else {
            unreachable!("`opt_or_given` lowers a `??` over a `T?`")
        };
        let some = self.is_some(value.ty, &v);
        let inner = self.unwrap_opt(value.ty, v);
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        self.out.push(Vec::new());
        let d = self.expr(default);
        for (o, x) in outs.iter().zip(d) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        let missing = self.out.pop().expect("the branch");
        let there = outs
            .iter()
            .zip(inner)
            .map(|(o, x)| Inst::Set(*o, Expr::Op(x)))
            .collect();
        self.emit_if(some, there, missing);
        outs.into_iter().map(Operand::Local).collect()
    }

    fn expr_opt_exit(&mut self, e: &TE) -> Vec<Operand> {
        let TK::OptExit { value, .. } = &e.kind else {
            unreachable!("`expr_opt_exit` lowers its own kind")
        };
        let v = self.expr(value);
        self.opt_exit_given(e, v)
    }

    /// [`Self::expr_opt_exit`] on the value's operands `v`, already worked out (a
    /// wait's, by its site).
    fn opt_exit_given(&mut self, e: &TE, v: Vec<Operand>) -> Vec<Operand> {
        let TK::OptExit { value, exit } = &e.kind else {
            unreachable!("`opt_exit_given` lowers a `?? return` over a `T?`")
        };
        let some = self.is_some(value.ty, &v);
        let inner = self.unwrap_opt(value.ty, v);
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        for (o, x) in outs.iter().zip(inner) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        let none = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, some));
        self.out.push(Vec::new());
        self.stmt_plain(exit);
        let leave = self.out.pop().expect("the way out");
        self.emit_if(none, leave, vec![]);
        outs.into_iter().map(Operand::Local).collect()
    }

    fn expr_to_float(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ToFloat(x) = &e.kind else {
            unreachable!("`expr_to_float` lowers its own kind")
        };
        // A value of no type (code with errors, lowered anyway) has no operand.
        let Some(v) = self.expr(x).first().cloned() else {
            return flat(e.ty).into_iter().map(zero_of).collect();
        };
        vec![self.set(ValTy::F64, Expr::Un(UnOp::I64ToF64, ValTy::I64, v))]
    }

    fn expr_to_int(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ToInt(mode, x) = &e.kind else {
            unreachable!("`expr_to_int` lowers its own kind")
        };
        // A value of no type (code with errors, lowered anyway) has no operand.
        let Some(v) = self.expr(x).first().cloned() else {
            return flat(e.ty).into_iter().map(zero_of).collect();
        };
        let r = match mode {
            RoundMode::Floor => self.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, v)),
            RoundMode::Ceil => self.set(ValTy::F64, Expr::Un(UnOp::FCeil, ValTy::F64, v)),
            RoundMode::Nearest => {
                // Halves away from zero, exactly (call F): the whole part
                // towards zero, and one more when what is left is a half
                // or over. `x - trunc(x)` is exact for every float (from
                // 2^52 it is 0), where `x + 0.5` can round: the largest
                // float under a half would come to 1, and an odd whole
                // number from 2^52 to the even one above.
                let half = Operand::F64(0.5f64.to_bits());
                let one = Operand::F64(1f64.to_bits());
                let neg = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::F64, v.clone(), Operand::F64(0)),
                );
                let down = self.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, v.clone()));
                let up = self.set(ValTy::F64, Expr::Un(UnOp::FCeil, ValTy::F64, v.clone()));
                let whole = self.temp(ValTy::F64);
                self.emit_if(
                    neg.clone(),
                    vec![Inst::Set(whole, Expr::Op(up))],
                    vec![Inst::Set(whole, Expr::Op(down))],
                );
                let left = self.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::Sub, ValTy::F64, v, Operand::Local(whole)),
                );
                let over = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::F64, left.clone(), half),
                );
                let under = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::LeS,
                        ValTy::F64,
                        left,
                        Operand::F64((-0.5f64).to_bits()),
                    ),
                );
                let out = self.temp(ValTy::F64);
                self.emit(Inst::Set(out, Expr::Op(Operand::Local(whole))));
                self.emit_if(
                    over,
                    vec![Inst::Set(
                        out,
                        Expr::Bin(BinOp::Add, ValTy::F64, Operand::Local(whole), one.clone()),
                    )],
                    vec![],
                );
                self.emit_if(
                    under,
                    vec![Inst::Set(
                        out,
                        Expr::Bin(BinOp::Sub, ValTy::F64, Operand::Local(whole), one),
                    )],
                    vec![],
                );
                Operand::Local(out)
            }
        };
        vec![self.set(ValTy::I64, Expr::Un(UnOp::F64ToI64, ValTy::F64, r))]
    }

    #[inline(never)]
    fn expr_str(&mut self, e: &TE) -> Vec<Operand> {
        let (TK::Str(s) | TK::Asset(s)) = &e.kind else {
            unreachable!("`expr_str` lowers its own kind")
        };
        // Text for each reader: its message, a key and no arguments [C11;
        // screens-text-1].
        if e.ty == Ty::Text && self.names.text.is_some() {
            return self.text_literal(s, e.range);
        }
        let len = s.len() as i32;
        let d = self.data(s.as_bytes().to_vec());
        // A block a brush's code names: its value and type, through the stroke's
        // table [rung 16].
        if self.layout.tool
            && Some(e.ty) == self.names.tool_value
            && let Some(named) = self.names.tool_named.clone()
        {
            let value = self.temp(ValTy::I32);
            let ty = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(named),
                args: vec![Operand::Data(d), Operand::I32(len)],
                results: vec![value, ty],
            });
            return vec![Operand::Local(value), Operand::Local(ty)];
        }
        vec![Operand::Data(d), Operand::I32(len)]
    }

    fn expr_struct_lit(&mut self, e: &TE) -> Vec<Operand> {
        let TK::StructLit { fields, order } = &e.kind else {
            unreachable!("`expr_struct_lit` lowers its own kind")
        };
        // Each field's value is worked out in the order the literal writes
        // them (the checker's `order`: call A), and the struct is its
        // fields' values in declared order.
        let mut vals: Vec<Vec<Operand>> = vec![Vec::new(); fields.len()];
        for &i in order {
            vals[i] = self.expr(&fields[i]);
        }
        vals.into_iter().flatten().collect()
    }

    fn expr_field(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Field { base, index } = &e.kind else {
            unreachable!("`expr_field` lowers its own kind")
        };
        let v = self.expr(base);
        let (start, len) = field_span(base.ty, *index);
        let out = v[start..start + len].to_vec();
        self.share_map(e.ty, &out);
        out
    }

    /// A unit var's value. A map read as a value is held twice from here on
    /// ([`Self::share_map`]) [lang-core-2].
    fn expr_var(&mut self, i: usize) -> Vec<Operand> {
        let slot = self.layout.var(i);
        let v = self.load_slot(slot);
        self.share_map(slot.ty, &v);
        v
    }

    /// A map value read out of where it is kept (a local, a var, a field, an item
    /// or an entry) is held twice from here on: its rows are marked as read, so a
    /// change through either holder is made in new rows and the other keeps what
    /// it had ([`crate::maps::ROOM`]) [A5; lang-core-2]. Nothing for any other value.
    fn share_map(&mut self, ty: Ty, vals: &[Operand]) {
        let rows = match ty {
            Ty::Map(_) => vals.first(),
            Ty::Opt(t) if matches!(*t, Ty::Map(_)) => vals.get(1),
            _ => None,
        };
        let Some(rows) = rows.cloned() else { return };
        let some = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, rows.clone(), Operand::I32(0)),
        );
        let flag = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                rows,
                Operand::I32(crate::maps::HEADER - crate::maps::READ_AT as i32),
            ),
        );
        self.emit_if(
            some,
            vec![Inst::Store {
                ty: MemTy::I32,
                addr: flag,
                offset: 0,
                value: Operand::I32(1),
            }],
            vec![],
        );
    }

    /// Where a map's rows are and how many, for what it is asked: read where it is
    /// kept, not copied (a var's or a local's slots), else worked out [lang-core-2].
    fn map_value_rows(&mut self, m: &TE) -> Vec<Operand> {
        match &m.kind {
            TK::Var(i) => self.load_slot(self.layout.var(*i)),
            TK::Local(id) => self.slots[id.0 as usize]
                .iter()
                .map(|l| Operand::Local(*l))
                .collect(),
            _ => self.expr(m),
        }
    }

    /// A map key's values as a row keeps them and a lookup takes them: an enum's
    /// case as an int, so the row's eight bytes are all its own [lang-core-2].
    fn key_values(&mut self, key_ty: Ty, ks: Vec<Operand>) -> Vec<Operand> {
        match (key_ty, ks.first()) {
            (Ty::Enum(_), Some(k)) => {
                vec![self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, k.clone()))]
            }
            _ => ks,
        }
    }

    /// The type a map's key row is stored as: an enum's case as an int.
    fn key_stored(key_ty: Ty) -> Ty {
        match key_ty {
            Ty::Enum(_) => Ty::Int,
            other => other,
        }
    }

    /// `m[k]`, `m[k, or: d]`, `m.contains(k)` and, from a `var` local,
    /// `m.remove(k)` on a map that is not read through its unit var
    /// [A5; lang-core-2].
    fn expr_map_at(&mut self, e: &TE) -> Vec<Operand> {
        let TK::MapAt { op, home, key, or } = &e.kind else {
            unreachable!("`expr_map_at` lowers its own kind")
        };
        let (map_ty, v) = match home {
            patina_sema::thir::MapHome::Local(id) => (
                self.body.local(*id).ty,
                self.slots[id.0 as usize]
                    .iter()
                    .map(|l| Operand::Local(*l))
                    .collect::<Vec<_>>(),
            ),
            patina_sema::thir::MapHome::Value(m) => (m.ty, self.map_value_rows(m)),
        };
        let Some((key_ty, ty)) = map_ty.map_types() else {
            return flat(e.ty).into_iter().map(zero_of).collect();
        };
        let (rows, n) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(rows, Expr::Op(v[0].clone())));
        self.emit(Inst::Set(n, Expr::Op(v[1].clone())));
        let ks = self.expr(key);
        let ks = self.key_values(key_ty, ks);
        let stride = map_stride(key_ty, ty);
        let at = self.map_find(key_ty, Operand::Local(rows), Operand::Local(n), stride, &ks);
        let there = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, at.clone(), Operand::I32(0)),
        );
        if *op == MapOp::Contains {
            return vec![there];
        }
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        self.out.push(Vec::new());
        let row = self.row_at(Operand::Local(rows), at.clone(), stride);
        let vals = self.load_row(ty, row, key_width(key_ty));
        let got = if or.is_some() {
            vals
        } else {
            some_of(ty, vals)
        };
        for (o, x) in outs.iter().zip(got) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        if *op == MapOp::Remove
            && let patina_sema::thir::MapHome::Local(id) = home
        {
            let new = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(crate::maps::CUT.into()),
                args: vec![
                    Operand::Local(rows),
                    Operand::Local(n),
                    Operand::I32(stride as i32),
                    at,
                ],
                results: vec![new],
            });
            let count = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Sub, ValTy::I32, Operand::Local(n), Operand::I32(1)),
            );
            self.write_place(Place::Local(*id), vec![Operand::Local(new), count]);
        }
        let found = self.out.pop().expect("the branch");
        // Not there: none, or the default worked out now.
        self.out.push(Vec::new());
        let missing = match or {
            Some(d) => self.expr(d),
            None => none_of(e.ty),
        };
        for (o, x) in outs.iter().zip(missing) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        let other = self.out.pop().expect("the branch");
        self.emit_if(there, found, other);
        let out: Vec<Operand> = outs.into_iter().map(Operand::Local).collect();
        if *op == MapOp::Get {
            self.share_map(e.ty, &out);
        }
        out
    }

    /// `m[k] = v` on a map a `var` local holds: the entry put in place of what the
    /// key held, or added after the others, in place when no one else reads the
    /// rows ([`crate::maps::ROOM`]) [A5; lang-core-2].
    fn expr_map_put(&mut self, e: &TE) -> Vec<Operand> {
        let TK::MapPut { local, key, value } = &e.kind else {
            unreachable!("`expr_map_put` lowers its own kind")
        };
        let Some((key_ty, ty)) = self.body.local(*local).ty.map_types() else {
            return vec![];
        };
        let ks = self.expr(key);
        let ks = self.key_values(key_ty, ks);
        let vals = self.expr(value);
        let slots = self.slots[local.0 as usize].clone();
        let (rows, n) = (Operand::Local(slots[0]), Operand::Local(slots[1]));
        let stride = map_stride(key_ty, ty);
        let at = self.map_find(key_ty, rows.clone(), n.clone(), stride, &ks);
        let there = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, at.clone(), Operand::I32(0)),
        );
        let extra = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, there.clone()));
        let new = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::maps::ROOM.into()),
            args: vec![rows, n.clone(), Operand::I32(stride as i32), extra.clone()],
            results: vec![new],
        });
        let index = self.temp(ValTy::I32);
        self.emit_if(
            there,
            vec![Inst::Set(index, Expr::Op(at))],
            vec![Inst::Set(index, Expr::Op(n.clone()))],
        );
        let row = self.row_at(Operand::Local(new), Operand::Local(index), stride);
        self.store_row(Self::key_stored(key_ty), row.clone(), 0, ks);
        self.store_row(ty, row, key_width(key_ty), vals);
        let count = self.set(ValTy::I32, Expr::Bin(BinOp::Add, ValTy::I32, n, extra));
        self.write_place(Place::Local(*local), vec![Operand::Local(new), count]);
        vec![]
    }

    /// `[1: a, 2: b]`: an empty map, each entry put in in written order as
    /// `m[k] = v` puts one, so a repeated key replaces the value and keeps its
    /// first place [A5; lang-core-4].
    fn expr_map_of(&mut self, e: &TE) -> Vec<Operand> {
        let TK::MapOf(entries) = &e.kind else {
            unreachable!("`expr_map_of` lowers its own kind")
        };
        let Some((key_ty, ty)) = e.ty.map_types() else {
            return vec![Operand::I32(0), Operand::I32(0)];
        };
        let (rows, n) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(rows, Expr::Op(Operand::I32(0))));
        self.emit(Inst::Set(n, Expr::Op(Operand::I32(0))));
        let stride = map_stride(key_ty, ty);
        for (k, v) in entries {
            let ks = self.expr(k);
            let ks = self.key_values(key_ty, ks);
            let vals = self.expr(v);
            let at = self.map_find(key_ty, Operand::Local(rows), Operand::Local(n), stride, &ks);
            let there = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::GeS, ValTy::I32, at.clone(), Operand::I32(0)),
            );
            let extra = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, there.clone()));
            let new = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(crate::maps::ROOM.into()),
                args: vec![
                    Operand::Local(rows),
                    Operand::Local(n),
                    Operand::I32(stride as i32),
                    extra.clone(),
                ],
                results: vec![new],
            });
            let index = self.temp(ValTy::I32);
            self.emit_if(
                there,
                vec![Inst::Set(index, Expr::Op(at))],
                vec![Inst::Set(index, Expr::Op(Operand::Local(n)))],
            );
            let row = self.row_at(Operand::Local(new), Operand::Local(index), stride);
            self.store_row(Self::key_stored(key_ty), row.clone(), 0, ks);
            self.store_row(ty, row, key_width(key_ty), vals);
            self.emit(Inst::Set(rows, Expr::Op(Operand::Local(new))));
            self.emit(Inst::Set(
                n,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(n), extra),
            ));
        }
        vec![Operand::Local(rows), Operand::Local(n)]
    }

    /// `m.count`, `.keys` and `.values` of a map value [A5; lang-core-2].
    fn expr_map_all_of(&mut self, e: &TE) -> Vec<Operand> {
        let TK::MapAllOf { op, map } = &e.kind else {
            unreachable!("`expr_map_all_of` lowers its own kind")
        };
        let Some((key_ty, ty)) = map.ty.map_types() else {
            return flat(e.ty).into_iter().map(zero_of).collect();
        };
        let v = self.map_value_rows(map);
        let (rows, n) = (v[0].clone(), v[1].clone());
        let kw = key_width(key_ty);
        let (offset, width, out) = match op {
            MapAll::Count => {
                return vec![self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, n))];
            }
            MapAll::Keys => (0, kw, list_stride(key_ty)),
            MapAll::Values => (kw, 8 * flat(ty).len() as u32, list_stride(ty)),
        };
        let list = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::maps::COLUMN.into()),
            args: vec![
                rows,
                n.clone(),
                Operand::I32(map_stride(key_ty, ty) as i32),
                Operand::I32(offset as i32),
                Operand::I32(width as i32),
                Operand::I32(out as i32),
            ],
            results: vec![list],
        });
        vec![Operand::Local(list), n]
    }

    fn expr_case_value(&mut self, e: &TE) -> Vec<Operand> {
        let TK::CaseValue { case, args } = &e.kind else {
            unreachable!("`expr_case_value` lowers its own kind")
        };
        let mut v: Vec<Operand> = flat(e.ty).into_iter().map(zero_of).collect();
        v[0] = Operand::I32(i32::from(*case));
        let (start, _) = case_span(e.ty, usize::from(*case));
        let mut k = start;
        for a in args {
            for x in self.expr(a) {
                v[k] = x;
                k += 1;
            }
        }
        v
    }

    /// `vals`, a value of type `ty`, kept eight bytes apart in memory of the run's own:
    /// where they are.
    fn cells_of(&mut self, ty: Ty, vals: &[Operand]) -> Operand {
        let cells = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::I32(8 * vals.len().max(1) as i32), Operand::I32(8)],
            results: vec![cells],
        });
        for (k, (v, t)) in vals.iter().zip(flat(ty)).enumerate() {
            self.emit(Inst::Store {
                ty: cell_of(t).0,
                addr: Operand::Local(cells),
                offset: 8 * k as u32,
                value: v.clone(),
            });
        }
        Operand::Local(cells)
    }

    fn expr_to_trait(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ToTrait { value, name } = &e.kind else {
            unreachable!("`expr_to_trait` lowers its own kind")
        };
        // The type's name, then its value's bytes (postcard): what a host
        // function taking a trait reads [X3].
        let vals = self.expr(value);
        let len = name.len() as i32;
        let d = self.data(name.as_bytes().to_vec());
        // A value a trait's call reads is as data is, a time its text; one a host's
        // function reads (keyed for it, no struct's name) is as the host's values are.
        if let Ty::Struct(s) = value.ty
            && s.name == *name
            && !written_inline(value.ty)
        {
            let cells = self.cells_of(value.ty, &vals);
            let (buf, n) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
            self.emit(Inst::Call {
                callee: Callee::Func(format!("{}{}", crate::DATA_ENCODE, s.name)),
                args: vec![cells],
                results: vec![buf, n],
            });
            return vec![
                Operand::Data(d),
                Operand::I32(len),
                Operand::Local(buf),
                Operand::Local(n),
            ];
        }
        let size = postcard_size(value.ty);
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::I32(size as i32), Operand::I32(8)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        let mut k = 0;
        self.postcard_out(value.ty, &vals, &mut k, p, e.range);
        let n = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Local(p),
                Operand::Local(buf),
            ),
        );
        vec![Operand::Data(d), Operand::I32(len), Operand::Local(buf), n]
    }

    /// A data script value none of the mod's own functions answers to, called with
    /// its one value for a `bool`: [`crate::DATA_CALL_SCRIPT`], which the backend
    /// makes [Q1; the owner's decision, 2026-12-05].
    fn expr_script_call(&mut self, name: &TE, arg: &TE) -> Vec<Operand> {
        let mut args = self.expr(name);
        // The run's entity, handle and lasting id: the world the script reads is
        // the one it is in, as `world` is the run's [O8; reach].
        args.push(Operand::Local(SELF_HANDLE));
        args.push(Operand::Local(SELF_ID));
        args.extend(self.expr(arg));
        let out = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::DATA_CALL_SCRIPT.into()),
            args,
            results: vec![out],
        });
        vec![Operand::Local(out)]
    }

    /// `v.dot(w)` and `v.without(along: w)`, each value read once [K14; base-lib-4].
    fn expr_vec_with(&mut self, e: &TE) -> Vec<Operand> {
        let TK::VecWith(op, a, b) = &e.kind else {
            unreachable!("`expr_vec_with` lowers its own kind")
        };
        let v = self.expr(a);
        let w = self.expr(b);
        let mul = |s: &mut Self, x: &Operand, y: &Operand| {
            s.set(
                ValTy::F64,
                Expr::Bin(BinOp::Mul, ValTy::F64, x.clone(), y.clone()),
            )
        };
        let add = |s: &mut Self, x: Operand, y: Operand| {
            s.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, x, y))
        };
        let dot = |s: &mut Self, x: &[Operand], y: &[Operand]| {
            let (p0, p1, p2) = (
                mul(s, &x[0], &y[0]),
                mul(s, &x[1], &y[1]),
                mul(s, &x[2], &y[2]),
            );
            let s01 = add(s, p0, p1);
            add(s, s01, p2)
        };
        match op {
            patina_sema::thir::VecWith::Dot => vec![dot(self, &v[..], &w[..])],
            patina_sema::thir::VecWith::Without => {
                // v - w * (v.w / w.w); all of v when w is zero.
                let vw = dot(self, &v[..], &w[..]);
                let ww = dot(self, &w[..], &w[..]);
                let zero = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::F64, ww.clone(), Operand::F64(0)),
                );
                let outs: Vec<Local> = (0..3).map(|_| self.temp(ValTy::F64)).collect();
                let then = outs
                    .iter()
                    .zip(&v)
                    .map(|(o, c)| Inst::Set(*o, Expr::Op(c.clone())))
                    .collect();
                let k = self.temp(ValTy::F64);
                let mut otherwise = vec![Inst::Set(
                    k,
                    Expr::Bin(BinOp::DivS, ValTy::F64, vw.clone(), ww.clone()),
                )];
                for (i, o) in outs.iter().enumerate() {
                    let part = self.temp(ValTy::F64);
                    otherwise.push(Inst::Set(
                        part,
                        Expr::Bin(BinOp::Mul, ValTy::F64, w[i].clone(), Operand::Local(k)),
                    ));
                    otherwise.push(Inst::Set(
                        *o,
                        Expr::Bin(BinOp::Sub, ValTy::F64, v[i].clone(), Operand::Local(part)),
                    ));
                }
                self.emit_if(zero, then, otherwise);
                outs.into_iter().map(Operand::Local).collect()
            }
        }
    }

    /// `sin(angle)`, `pow(x, y)`, …: a call of the maths runtime's function, the
    /// engine's deterministic version [P7]. An angle is its radians and every
    /// argument a float, so each is one `f64`.
    fn expr_maths(&mut self, e: &TE) -> Vec<Operand> {
        use patina_sema::thir::Maths as M;
        let TK::Maths(f, xs) = &e.kind else {
            unreachable!("`expr_maths` lowers its own kind")
        };
        let args = xs.iter().map(|x| self.expr(x)[0].clone()).collect();
        let name = match f {
            M::Sin => crate::maths::SIN,
            M::Cos => crate::maths::COS,
            M::Tan => crate::maths::TAN,
            M::Asin => crate::maths::ASIN,
            M::Acos => crate::maths::ACOS,
            M::Atan => crate::maths::ATAN,
            M::Atan2 => crate::maths::ATAN2,
            M::Exp => crate::maths::EXP,
            M::Ln => crate::maths::LN,
            M::Pow => crate::maths::POW,
            M::Sqrt => crate::maths::SQRT,
        };
        let out = self.temp(ValTy::F64);
        self.emit(Inst::Call {
            callee: Callee::Func(name.into()),
            args,
            results: vec![out],
        });
        vec![Operand::Local(out)]
    }

    fn expr_vec_op(&mut self, e: &TE) -> Vec<Operand> {
        let TK::VecOp(op, x) = &e.kind else {
            unreachable!("`expr_vec_op` lowers its own kind")
        };
        let v = self.expr(x);
        let sq = |s: &mut Self, a: &Operand| {
            s.set(
                ValTy::F64,
                Expr::Bin(BinOp::Mul, ValTy::F64, a.clone(), a.clone()),
            )
        };
        let (x2, y2, z2) = (sq(self, &v[0]), sq(self, &v[1]), sq(self, &v[2]));
        let s = self.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, x2, y2));
        let s = self.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, s, z2));
        let len = self.set(ValTy::F64, Expr::Un(UnOp::FSqrt, ValTy::F64, s));
        match op {
            patina_sema::thir::VecOp::Length => vec![len],
            patina_sema::thir::VecOp::Normal => {
                // A zero vector has no direction: it stays zero.
                let zero = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::F64, len.clone(), Operand::F64(0)),
                );
                let outs: Vec<Local> = (0..3).map(|_| self.temp(ValTy::F64)).collect();
                let then = outs
                    .iter()
                    .map(|o| Inst::Set(*o, Expr::Op(Operand::F64(0))))
                    .collect();
                let otherwise = outs
                    .iter()
                    .zip(&v)
                    .map(|(o, c)| {
                        Inst::Set(
                            *o,
                            Expr::Bin(BinOp::DivS, ValTy::F64, c.clone(), len.clone()),
                        )
                    })
                    .collect();
                self.emit_if(zero, then, otherwise);
                outs.into_iter().map(Operand::Local).collect()
            }
        }
    }

    fn expr_local(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Local(id) = &e.kind else {
            unreachable!("`expr_local` lowers its own kind")
        };
        if !self.peek {
            self.disown(*id);
        }
        let slots = self.slots[id.0 as usize].clone();
        if !self.body.local(*id).mutable {
            // A `let`, a parameter or a loop's name never changes while
            // its value is in use: its slots are its value.
            let v: Vec<Operand> = slots.into_iter().map(Operand::Local).collect();
            self.share_map(e.ty, &v);
            return v;
        }
        // A `var` can be assigned by what is worked out next (a later
        // operand, a later argument, the statement's own assignment), so
        // its value is copied now: a value is what it was when it was
        // worked out (call A).
        let v: Vec<Operand> = slots
            .into_iter()
            .map(|l| {
                let t = self.f.ty_of(l);
                self.set(t, Expr::Op(Operand::Local(l)))
            })
            .collect();
        self.share_map(e.ty, &v);
        v
    }

    /// A needed unit's synced var, read by client code [P6; rung 14]: from that
    /// unit's frame in the run's table, which the run decodes from the part the
    /// entity carries, as a call to the needed unit's function finds it. A
    /// `sync(owner)` var is on its owner's machine only: the backend is asked first,
    /// and ends the run on a machine without it ([`crate::OWNERS_PART`]).
    fn expr_need_var(&mut self, e: &TE) -> Vec<Operand> {
        let (unit, slot) = match &e.kind {
            TK::NeedVar { unit, var } => {
                (unit, self.names.need_layouts.get(unit).map(|l| l.var(*var)))
            }
            // A setting [D2]: in the same frame, after the vars.
            TK::NeedSetting { unit, setting } => (
                unit,
                self.names
                    .need_layouts
                    .get(unit)
                    .map(|l| l.setting(*setting)),
            ),
            _ => unreachable!("`expr_need_var` lowers its own kinds"),
        };
        let Some(slot) = slot else {
            self.emit(Inst::Trap);
            return flat(e.ty).into_iter().map(zero_of).collect();
        };
        if let TK::NeedVar { var, .. } = &e.kind
            && self.names.need_owners.contains(&(*unit, *var))
        {
            self.emit(Inst::Call {
                callee: Callee::Func(format!("{}{unit}", crate::OWNERS_PART)),
                args: vec![Operand::Local(CTX)],
                results: vec![],
            });
        }
        let frame = self.temp(ValTy::I32);
        self.emit(Inst::Set(
            frame,
            Expr::Load {
                ty: MemTy::I32,
                addr: Operand::Local(CTX),
                offset: ctx_offset(*unit),
            },
        ));
        let own = std::mem::replace(&mut self.frame, frame);
        if matches!(e.kind, TK::NeedSetting { .. }) {
            self.asset_setting(slot);
        }
        let v = self.load_slot(slot);
        self.frame = own;
        v
    }

    /// `other.Part.reach` in client code [D3]: the part holding the member, read
    /// from the entity as this machine holds it into a fresh frame of the
    /// unit ([`crate::REMOTE_PART`]), and the member's slot of that frame.
    #[inline(never)]
    fn expr_remote_read(&mut self, e: &TE) -> Vec<Operand> {
        let TK::RemoteRead {
            entity,
            unit,
            member,
            setting,
        } = &e.kind
        else {
            unreachable!("`expr_remote_read` lowers its own kind")
        };
        let on = self.expr(entity);
        let Some(layout) = self.names.need_layouts.get(unit).cloned() else {
            self.emit(Inst::Trap);
            return flat(e.ty).into_iter().map(zero_of).collect();
        };
        let (slot, part) = if *setting {
            (layout.setting(*member), "settings")
        } else if self.names.need_owners.contains(&(*unit, *member)) {
            (layout.var(*member), "owner")
        } else {
            (layout.var(*member), "replicated")
        };
        let frame = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::remote_part_name(*unit, part)),
            args: vec![on[0].clone()],
            results: vec![frame],
        });
        let own = std::mem::replace(&mut self.frame, frame);
        if *setting {
            self.asset_setting(slot);
        }
        let v = self.load_slot(slot);
        self.frame = own;
        v
    }

    fn expr_unary(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Unary(op, x) = &e.kind else {
            unreachable!("`expr_unary` lowers its own kind")
        };
        let v = self.expr(x);
        match op {
            TU::Neg if is_vec(x.ty) => v
                .into_iter()
                .map(|c| self.set(ValTy::F64, Expr::Un(UnOp::FNeg, ValTy::F64, c)))
                .collect(),
            TU::Neg if x.ty.is_floating() => {
                vec![self.set(ValTy::F64, Expr::Un(UnOp::FNeg, ValTy::F64, v[0].clone()))]
            }
            TU::Neg => {
                let min = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, v[0].clone(), Operand::I64(i64::MIN)),
                );
                self.fault_if(
                    min,
                    "`-` overflowed: the smallest int has no positive int".into(),
                    e.range,
                );
                vec![self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), v[0].clone()),
                )]
            }
            TU::Not => {
                vec![self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, v[0].clone()))]
            }
        }
    }

    /// Every entry of a kind of data: the backend's glue reads and decodes them
    /// (`patina.data.all.<kind>`), a list in this run's memory [Q2].
    #[inline(never)]
    fn expr_data_all(&mut self, kind: u16) -> Vec<Operand> {
        let ptr = self.temp(ValTy::I32);
        let n = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(format!("{}{kind}", crate::DATA_ALL)),
            args: vec![],
            results: vec![ptr, n],
        });
        vec![Operand::Local(ptr), Operand::Local(n)]
    }

    /// `print(…)` at `level`: the text, with the print's site (out of line, as
    /// every arm with locals of its own: [`Self::expr`] is on every level's path).
    #[inline(never)]
    fn expr_print(&mut self, level: u8, text: &TE, memory: bool, at: TextRange) -> Vec<Operand> {
        // `print.memory(…)`: the count is read before the line's words are made.
        let used = memory.then(|| self.heap_used());
        let mut args = self.expr(text);
        if let Some(used) = used {
            let words = !matches!(&text.kind, TK::Str(s) if s.is_empty());
            args = self.memory_line(if words { args } else { vec![] }, used);
        }
        // Text for each reader is a message: the log shows its key and arguments,
        // which the host backend writes as the host takes them (screens-text-1 E5).
        let print = if text.ty == Ty::Text && self.names.text.is_some() && args.len() == 2 {
            crate::PRINT_TEXT
        } else {
            crate::PRINT
        };
        let pos = self.pos(at);
        self.sites.push(pos);
        args.push(Operand::I32(self.sites.len() as i32 - 1));
        self.emit(Inst::Call {
            callee: Callee::Func(format!("{print}{level}")),
            args,
            results: vec![],
        });
        vec![]
    }

    /// The bytes the run's heap holds, as an `int`: the heap pointer less the heap's
    /// base. The allocator only bumps the pointer, and the heap starts again only
    /// after the run, so this is also the most the run has held so far. Reading it
    /// costs two `global.get`s, a subtraction and a widening; the allocator is as it
    /// was.
    fn heap_used(&mut self) -> Local {
        let used = self.temp(ValTy::I32);
        self.emit(Inst::Set(
            used,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Global(crate::HEAP),
                Operand::Global(crate::HEAP_BASE),
            ),
        ));
        let wide = self.temp(ValTy::I64);
        self.emit(Inst::Set(
            wide,
            Expr::Un(UnOp::ExtendU, ValTy::I32, Operand::Local(used)),
        ));
        wide
    }

    /// `print.memory(…)`'s line: its words (a `string`'s pointer and length; none
    /// for `print.memory()`), then the count [`Self::heap_used`] read.
    fn memory_line(&mut self, words: Vec<Operand>, used: Local) -> Vec<Operand> {
        let count = self.int_text(Operand::Local(used));
        let mut pieces = Vec::new();
        if let [ptr, len] = &words[..] {
            pieces.push((ptr.clone(), len.clone()));
            pieces.push(self.words(": "));
        }
        pieces.push(count);
        pieces.push(self.words(" bytes in use"));
        self.text_of(pieces)
    }

    /// A data record's trait value in a `string`: its struct's name, the value's
    /// first two flat values [rung 13, after stage 6].
    #[inline(never)]
    fn expr_trait_name(&mut self, x: &TE) -> Vec<Operand> {
        let mut v = self.expr(x);
        v.truncate(2);
        v
    }

    /// `x.names` [Q7; versioning-1]: the backend's [`crate::TRAIT_NAMES`] for the
    /// value's trait, given its struct's name.
    fn expr_trait_names(&mut self, x: &TE) -> Vec<Operand> {
        let Ty::Trait(t) = x.ty else {
            unreachable!("`names` is a trait value's")
        };
        let v = self.expr(x);
        let results = vec![self.temp(ValTy::I32), self.temp(ValTy::I32)];
        self.emit(Inst::Call {
            callee: Callee::Func(format!("{}{t}", crate::TRAIT_NAMES)),
            args: v[..2].to_vec(),
            results: results.clone(),
        });
        results.into_iter().map(Operand::Local).collect()
    }

    /// What a `string` is asked [C02]: `starts_with`, `after`, `ends_with` and
    /// `before` in place, onto `str_eq`; the rest by the runtime's string functions
    /// (`crate::strings`), which a module carries only when its code calls them.
    #[inline(never)]
    fn expr_str_op(&mut self, op: StrOp, s: &TE, arg: Option<&TE>) -> Vec<Operand> {
        use crate::strings as rt;
        let call = |lw: &mut Self, name: &str, args: Vec<Operand>, results: &[ValTy]| {
            let rs: Vec<Local> = results.iter().map(|t| lw.temp(*t)).collect();
            lw.emit(Inst::Call {
                callee: Callee::Func(name.into()),
                args,
                results: rs.clone(),
            });
            rs.into_iter().map(Operand::Local).collect::<Vec<_>>()
        };
        let pair = [ValTy::I32, ValTy::I32];
        match (op, arg) {
            (StrOp::StartsWith | StrOp::After, Some(x)) => {
                self.expr_str_prefix(op == StrOp::After, s, x)
            }
            (StrOp::EndsWith | StrOp::Before, Some(x)) => {
                self.expr_str_suffix(op == StrOp::Before, s, x)
            }
            (StrOp::Contains, Some(x)) => {
                let mut args = self.expr(s);
                args.extend(self.expr(x));
                args.push(Operand::I32(0));
                let at = call(self, rt::FIND, args, &[ValTy::I32]);
                vec![self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, at[0].clone(), Operand::I32(0)),
                )]
            }
            (StrOp::First | StrOp::Last, Some(n)) => {
                let mut args = self.expr(s);
                args.extend(self.expr(n));
                let f = if op == StrOp::First {
                    rt::FIRST
                } else {
                    rt::LAST
                };
                call(self, f, args, &pair)
            }
            (StrOp::Split, Some(x)) => {
                let mut args = self.expr(s);
                args.extend(self.expr(x));
                call(self, rt::SPLIT, args, &pair)
            }
            (StrOp::At, Some(i)) => self.expr_str_at(s, i),
            (StrOp::Length, _) => {
                let args = self.expr(s);
                call(self, rt::LENGTH, args, &[ValTy::I64])
            }
            (StrOp::Trimmed, _) => {
                let args = self.expr(s);
                call(self, rt::TRIM, args, &pair)
            }
            (StrOp::Lowercased | StrOp::Uppercased, _) => {
                let mut args = self.expr(s);
                // The bytes to change, and by how much: `A`–`Z` up to `a`–`z`, or down.
                let (from, to, add) = if op == StrOp::Lowercased {
                    (65, 90, 32)
                } else {
                    (97, 122, -32)
                };
                args.extend([Operand::I32(from), Operand::I32(to), Operand::I32(add)]);
                call(self, rt::CASE, args, &pair)
            }
            // A text's key, where only words can go [C11; screens-text-1].
            (StrOp::TextKey, _) => {
                let args = self.expr(s);
                call(self, crate::text::KEY, args, &pair)
            }
            // A moment, a time of day or a float as it stands in text [A8].
            (StrOp::MomentText | StrOp::ClockText | StrOp::FloatText, _) => {
                let args = self.expr(s);
                let f = match op {
                    StrOp::MomentText => rt::MOMENT_TEXT,
                    StrOp::ClockText => rt::CLOCK_TEXT,
                    _ => rt::FLOAT_TEXT,
                };
                call(self, f, args, &pair)
            }
            // The checker gives every function its argument.
            (_, None) => unreachable!("`{}` without its argument", op.name()),
        }
    }

    /// `s[i]`: the character at place `i` from 0, a `string?` of that one character,
    /// `none` outside the string [the owner's decision, 2026-12-05]. The first `i`
    /// characters (`str_first`) end at the byte where character `i` starts; when
    /// they end before the string does, that character is the rest's first. A
    /// slice of `s`, as `first(n)` is: nothing is copied, nothing traps.
    #[inline(never)]
    fn expr_str_at(&mut self, s: &TE, index: &TE) -> Vec<Operand> {
        use crate::strings as rt;
        let sv = self.expr(s);
        let iv = self.expr(index);
        let (sp, sl, i) = (sv[0].clone(), sv[1].clone(), iv[0].clone());
        let (yes, ptr, len) = (
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
        );
        for l in [yes, ptr, len] {
            self.emit(Inst::Set(l, Expr::Op(Operand::I32(0))));
        }
        let placed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I64, i.clone(), Operand::I64(0)),
        );
        let (fp, fl) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        let more = self.temp(ValTy::I32);
        let (rp, rl) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        let (cp, cl) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        let inside = vec![
            Inst::Set(
                rp,
                Expr::Bin(BinOp::Add, ValTy::I32, sp.clone(), Operand::Local(fl)),
            ),
            Inst::Set(
                rl,
                Expr::Bin(BinOp::Sub, ValTy::I32, sl.clone(), Operand::Local(fl)),
            ),
            Inst::Call {
                callee: Callee::Func(rt::FIRST.into()),
                args: vec![Operand::Local(rp), Operand::Local(rl), Operand::I64(1)],
                results: vec![cp, cl],
            },
            Inst::Set(yes, Expr::Op(Operand::I32(1))),
            Inst::Set(ptr, Expr::Op(Operand::Local(cp))),
            Inst::Set(len, Expr::Op(Operand::Local(cl))),
        ];
        self.emit_if(
            placed,
            vec![
                Inst::Call {
                    callee: Callee::Func(rt::FIRST.into()),
                    args: vec![sp, sl.clone(), i],
                    results: vec![fp, fl],
                },
                Inst::Set(
                    more,
                    Expr::Bin(BinOp::LtU, ValTy::I32, Operand::Local(fl), sl),
                ),
                Inst::If {
                    cond: Operand::Local(more),
                    then: inside,
                    otherwise: vec![],
                },
            ],
            vec![],
        );
        vec![
            Operand::Local(yes),
            Operand::Local(ptr),
            Operand::Local(len),
        ]
    }

    /// `s.ends_with(x)`: `x` no longer than `s` and the same as its end; and
    /// `s.before(x)`: then the rest of `s` before it, else `none` [C02].
    #[inline(never)]
    fn expr_str_suffix(&mut self, before: bool, s: &TE, suffix: &TE) -> Vec<Operand> {
        let sv = self.expr(s);
        let xv = self.expr(suffix);
        let (sp, sl, xp, xl) = (sv[0].clone(), sv[1].clone(), xv[0].clone(), xv[1].clone());
        let yes = self.temp(ValTy::I32);
        self.emit(Inst::Set(yes, Expr::Op(Operand::I32(0))));
        let fits = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeU, ValTy::I32, sl.clone(), xl.clone()),
        );
        let left = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Sub, ValTy::I32, sl, xl.clone()),
        );
        let eq = self.temp(ValTy::I32);
        let tail = self.temp(ValTy::I32);
        self.emit_if(
            fits,
            vec![
                Inst::Set(
                    tail,
                    Expr::Bin(BinOp::Add, ValTy::I32, sp.clone(), left.clone()),
                ),
                Inst::Call {
                    callee: Callee::Func(crate::runtime::STR_EQ.into()),
                    args: vec![Operand::Local(tail), xl.clone(), xp, xl],
                    results: vec![eq],
                },
                Inst::Set(yes, Expr::Op(Operand::Local(eq))),
            ],
            vec![],
        );
        if !before {
            return vec![Operand::Local(yes)];
        }
        let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(ptr, Expr::Op(Operand::I32(0))));
        self.emit(Inst::Set(len, Expr::Op(Operand::I32(0))));
        self.emit_if(
            Operand::Local(yes),
            vec![Inst::Set(ptr, Expr::Op(sp)), Inst::Set(len, Expr::Op(left))],
            vec![],
        );
        vec![
            Operand::Local(yes),
            Operand::Local(ptr),
            Operand::Local(len),
        ]
    }

    /// `s.starts_with(p)`: `p` no longer than `s` and the same as its start; and
    /// `s.after(p)`: then the rest of `s`, else `none` [rung 13, after stage 6].
    #[inline(never)]
    fn expr_str_prefix(&mut self, after: bool, s: &TE, prefix: &TE) -> Vec<Operand> {
        let sv = self.expr(s);
        let pv = self.expr(prefix);
        let (sp, sl, pp, pl) = (sv[0].clone(), sv[1].clone(), pv[0].clone(), pv[1].clone());
        let yes = self.temp(ValTy::I32);
        self.emit(Inst::Set(yes, Expr::Op(Operand::I32(0))));
        let fits = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeU, ValTy::I32, sl.clone(), pl.clone()),
        );
        let eq = self.temp(ValTy::I32);
        self.emit_if(
            fits,
            vec![
                Inst::Call {
                    callee: Callee::Func(crate::runtime::STR_EQ.into()),
                    args: vec![sp.clone(), pl.clone(), pp, pl.clone()],
                    results: vec![eq],
                },
                Inst::Set(yes, Expr::Op(Operand::Local(eq))),
            ],
            vec![],
        );
        if !after {
            return vec![Operand::Local(yes)];
        }
        let rest = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Add, ValTy::I32, sp, pl.clone()),
        );
        let left = self.set(ValTy::I32, Expr::Bin(BinOp::Sub, ValTy::I32, sl, pl));
        let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(ptr, Expr::Op(Operand::I32(0))));
        self.emit(Inst::Set(len, Expr::Op(Operand::I32(0))));
        self.emit_if(
            Operand::Local(yes),
            vec![
                Inst::Set(ptr, Expr::Op(rest)),
                Inst::Set(len, Expr::Op(left)),
            ],
            vec![],
        );
        vec![
            Operand::Local(yes),
            Operand::Local(ptr),
            Operand::Local(len),
        ]
    }

    /// `entity.add(C)`: the backend's add for unit `c` [rung 13].
    #[inline(never)]
    fn expr_add(&mut self, entity: &TE, c: u16) -> Vec<Operand> {
        let args = self.expr(entity);
        self.emit(Inst::Call {
            callee: Callee::Func(format!("{}{c}", crate::ADD_UNIT)),
            args,
            results: vec![],
        });
        vec![]
    }

    /// `out.add(q)`: a list one row longer, `q` written after the old rows, kept in
    /// `out`'s slots. The rows stay where they are when they end the heap
    /// ([`crate::lists::PUSH`]), and are copied otherwise. Whether `out` alone holds
    /// its rows afterwards ([`Lw::owned`]) is kept for `xs[i] = v`.
    #[inline(never)]
    fn expr_list_add(&mut self, local: LocalId, item: &TE) -> Vec<Operand> {
        let vals = self.expr(item);
        let slots = self.slots[local.0 as usize].clone();
        let (ptr, n) = (slots[0], slots[1]);
        let stride = list_stride(item.ty);
        let new = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::lists::PUSH.into()),
            args: vec![
                Operand::Local(ptr),
                Operand::Local(n),
                Operand::I32(stride as i32),
            ],
            results: vec![new],
        });
        if let Some(flag) = self.owned.get(&local.0).copied() {
            // Its own afterwards: rows PUSH copied are new, and rows it held alone
            // and grew in place are still its alone.
            let moved = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Ne,
                    ValTy::I32,
                    Operand::Local(new),
                    Operand::Local(ptr),
                ),
            );
            let held = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Ne, ValTy::I32, Operand::Local(flag), Operand::I32(0)),
            );
            let same = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(flag),
                    Operand::Local(ptr),
                ),
            );
            let kept = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, held, same));
            let own = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, moved, kept));
            self.emit_if(
                own,
                vec![Inst::Set(flag, Expr::Op(Operand::Local(new)))],
                vec![Inst::Set(flag, Expr::Op(Operand::I32(0)))],
            );
        }
        let at = self.row_at(Operand::Local(new), Operand::Local(n), stride);
        self.store_row(item.ty, at, 0, vals);
        let more = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(n), Operand::I32(1)),
        );
        self.emit(Inst::Set(ptr, Expr::Op(Operand::Local(new))));
        self.emit(Inst::Set(n, Expr::Op(more)));
        vec![]
    }

    /// `new`: room for `more` rows of `stride` bytes, the first `n` copied from
    /// `rows`.
    fn copied_rows(&mut self, new: Local, rows: Operand, n: Operand, more: Operand, stride: i32) {
        let bytes = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Mul, ValTy::I32, more, Operand::I32(stride)),
        );
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![bytes, Operand::I32(8)],
            results: vec![new],
        });
        self.copy_rows(Operand::Local(new), rows, n, stride as u32);
    }

    /// `xs[i] = v` on a `var` local that may own its rows ([`Lw::owned`]): row `i`
    /// written where it is when `xs` alone holds the rows, else in a copy that `xs`
    /// owns from then on. A place outside the list fails the run at the line, as
    /// [`Lw::expr_list_set`] says.
    fn list_set_owned(&mut self, local: LocalId, flag: Local, e: &TE) {
        let TK::ListSet {
            list,
            index,
            op,
            value,
        } = &e.kind
        else {
            unreachable!("`list_set_owned` lowers a list's write at a place")
        };
        let item = list.ty.item().unwrap_or(Ty::Error);
        let stride = list_stride(item);
        let v = self.list_operand(list);
        let i = self.expr(index);
        let x = self.expr(value);
        if v.len() < 2 || i.is_empty() {
            return;
        }
        let (rows, n) = (v[0].clone(), v[1].clone());
        let (inside, at) = self.list_place(i[0].clone(), n.clone());
        let outside = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, inside));
        self.fault_if(
            outside,
            "the list has no item at that place: its places count from 0 to one less than its count"
                .into(),
            index.range,
        );
        let new_vals = match op {
            Some(op) => {
                let row = self.row_at(rows.clone(), at.clone(), stride);
                let old = self.load_row(item, row, 0);
                self.binary_values(*op, item, value.ty, old, x, e.range)
            }
            None => x,
        };
        let held = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, Operand::Local(flag), Operand::I32(0)),
        );
        let same = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I32, Operand::Local(flag), rows.clone()),
        );
        let own = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, held, same));
        let new = self.temp(ValTy::I32);
        self.out.push(Vec::new());
        self.copied_rows(new, rows.clone(), n.clone(), n.clone(), stride as i32);
        let copy = self.out.pop().expect("the copy");
        self.emit_if(own, vec![Inst::Set(new, Expr::Op(rows))], copy);
        let to = self.row_at(Operand::Local(new), at, stride);
        self.store_row(item, to, 0, new_vals);
        let slots = self.slots[local.0 as usize].clone();
        self.emit(Inst::Set(slots[0], Expr::Op(Operand::Local(new))));
        self.emit(Inst::Set(slots[1], Expr::Op(n)));
        self.emit(Inst::Set(flag, Expr::Op(Operand::Local(new))));
    }

    /// The values a call gives a parameter that takes any number of them, as a
    /// list in this run's memory: each worked out in order, then put in its row
    /// [C12]. None is the empty list.
    fn expr_list_of(&mut self, ty: Ty, items: &[TE]) -> Vec<Operand> {
        if items.is_empty() {
            return vec![Operand::I32(0), Operand::I32(0)];
        }
        let item = ty.item().unwrap_or(Ty::Error);
        let vals: Vec<Vec<Operand>> = items.iter().map(|x| self.expr(x)).collect();
        let stride = list_stride(item) as i32;
        let rows = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::I32(stride * items.len() as i32), Operand::I32(8)],
            results: vec![rows],
        });
        for (k, v) in vals.into_iter().enumerate() {
            let at = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    Operand::Local(rows),
                    Operand::I32(stride * k as i32),
                ),
            );
            self.store_row(item, at, 0, v);
        }
        vec![Operand::Local(rows), Operand::I32(items.len() as i32)]
    }

    /// Temps for an item that may be missing, holding none: an item's values when
    /// its type has a value it never takes, else whether it is there and the values.
    fn opt_temps(&mut self, item: Ty) -> Vec<Local> {
        let none = none_of(Ty::opt(item));
        let tys = flat(Ty::opt(item));
        let out: Vec<Local> = tys.iter().map(|t| self.temp(*t)).collect();
        for (o, v) in out.iter().zip(none) {
            self.emit(Inst::Set(*o, Expr::Op(v)));
        }
        out
    }

    /// Fill [`Self::opt_temps`] with an item that is there.
    fn opt_fill(&mut self, item: Ty, out: &[Local], vals: Vec<Operand>) {
        for (o, v) in out.iter().zip(some_of(item, vals)) {
            self.emit(Inst::Set(*o, Expr::Op(v)));
        }
    }

    /// The `T?` of an item a list was looked through for: `vals`, when `found`. A type
    /// whose `none` is a value of its own (an enum's, an optional's) has no word before
    /// its values to say so in.
    fn found_or_none(&mut self, item: Ty, found: Operand, vals: Vec<Local>) -> Vec<Operand> {
        if item.has_niche() || matches!(item, Ty::Opt(_)) {
            let out = self.opt_temps(item);
            let there = out
                .iter()
                .zip(&vals)
                .map(|(o, v)| Inst::Set(*o, Expr::Op(Operand::Local(*v))))
                .collect();
            self.emit_if(found, there, vec![]);
            return out.into_iter().map(Operand::Local).collect();
        }
        let mut out = vec![found];
        out.extend(vals.into_iter().map(Operand::Local));
        out
    }

    /// Whether `index` (an int) is a place in a list of `n` items, and the place as
    /// an `i32`: one unsigned compare, so a place below 0 is outside too.
    fn list_place(&mut self, index: Operand, n: Operand) -> (Operand, Operand) {
        let n64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, n));
        let inside = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtU, ValTy::I64, index.clone(), n64),
        );
        let at = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, index));
        (inside, at)
    }

    /// `n` rows of `stride` bytes copied from `from` to `to`.
    fn copy_rows(&mut self, to: Operand, from: Operand, n: Operand, stride: u32) {
        let len = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Mul, ValTy::I32, n, Operand::I32(stride as i32)),
        );
        self.emit(Inst::Copy {
            dst: to,
            src: from,
            len,
        });
    }

    /// `xs[i]`: the row at `i` if it is in the list, else none [lang-core-2].
    fn expr_list_at(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ListAt { list, index } = &e.kind else {
            unreachable!("`expr_list_at` lowers its own kind")
        };
        let item = list.ty.item().unwrap_or(Ty::Error);
        let v = self.list_operand(list);
        let i = self.expr(index);
        let out = self.opt_temps(item);
        if v.len() < 2 || i.is_empty() {
            return out.into_iter().map(Operand::Local).collect();
        }
        let (inside, at) = self.list_place(i[0].clone(), v[1].clone());
        self.out.push(Vec::new());
        let row = self.row_at(v[0].clone(), at, list_stride(item));
        let vals = self.load_row(item, row, 0);
        self.opt_fill(item, &out, vals);
        let then = self.out.pop().expect("the branch");
        self.emit_if(inside, then, vec![]);
        let out: Vec<Operand> = out.into_iter().map(Operand::Local).collect();
        self.share_map(e.ty, &out);
        out
    }

    /// Item `index` of `list`, a place known to be in it (a waiting `for`'s turn)
    /// [lang-core-2].
    fn expr_list_item(&mut self, list: &TE, index: &TE) -> Vec<Operand> {
        let item = list.ty.item().unwrap_or(Ty::Error);
        let v = self.list_operand(list);
        let i = self.expr(index);
        if v.len() < 2 || i.is_empty() {
            return flat(item).into_iter().map(zero_of).collect();
        }
        let at = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, i[0].clone()));
        let row = self.row_at(v[0].clone(), at, list_stride(item));
        self.load_row(item, row, 0)
    }

    /// `xs[i] = v`: new rows, the old ones copied and row `i` written; a place
    /// outside the list fails the run at the line [lang-core-2]. On a `var` local's
    /// own rows the write is [`Lw::list_set_owned`]'s.
    fn expr_list_set(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ListSet {
            list,
            index,
            op,
            value,
        } = &e.kind
        else {
            unreachable!("`expr_list_set` lowers its own kind")
        };
        let item = list.ty.item().unwrap_or(Ty::Error);
        let stride = list_stride(item);
        // The list is read last: the index and the value may change it, and what
        // they did stays (`xs[0] = xs.remove(at: last) ?? 0`).
        let i = self.expr(index);
        let x = self.expr(value);
        let v = self.expr(list);
        if v.len() < 2 || i.is_empty() {
            return v;
        }
        let (rows, n) = (v[0].clone(), v[1].clone());
        let (inside, at) = self.list_place(i[0].clone(), n.clone());
        let outside = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, inside));
        self.fault_if(
            outside,
            "the list has no item at that place: its places count from 0 to one less than its count"
                .into(),
            index.range,
        );
        let row = self.row_at(rows.clone(), at.clone(), stride);
        let new_vals = match op {
            Some(op) => {
                let old = self.load_row(item, row, 0);
                self.binary_values(*op, item, value.ty, old, x, e.range)
            }
            None => x,
        };
        let bytes = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Mul,
                ValTy::I32,
                n.clone(),
                Operand::I32(stride as i32),
            ),
        );
        let new = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![bytes, Operand::I32(8)],
            results: vec![new],
        });
        self.copy_rows(Operand::Local(new), rows, n.clone(), stride);
        let to = self.row_at(Operand::Local(new), at, stride);
        self.store_row(item, to, 0, new_vals);
        vec![Operand::Local(new), n]
    }

    /// A change to the list in a place: `insert`, `remove(at:)` or `add`, made in
    /// new rows (or, for `add`, after the rows when they end the heap) and written
    /// back to the place [lang-core-2].
    fn expr_list_edit(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ListEdit {
            edit,
            place,
            index,
            value,
        } = &e.kind
        else {
            unreachable!("`expr_list_edit` lowers its own kind")
        };
        let list_ty = self.place_ty(*place);
        let item = list_ty.item().unwrap_or(Ty::Error);
        let stride = list_stride(item);
        let x = value.as_ref().map(|v| self.expr(v));
        let i = index.as_ref().map(|i| self.expr(i));
        let v = self.read_place(*place);
        if v.len() < 2 {
            return flat(e.ty).into_iter().map(zero_of).collect();
        }
        let (rows, n) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(rows, Expr::Op(v[0].clone())));
        self.emit(Inst::Set(n, Expr::Op(v[1].clone())));
        let more = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(n), Operand::I32(1)),
        );
        match edit {
            ListEdit::Push => {
                let new = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::lists::PUSH.into()),
                    args: vec![
                        Operand::Local(rows),
                        Operand::Local(n),
                        Operand::I32(stride as i32),
                    ],
                    results: vec![new],
                });
                let to = self.row_at(Operand::Local(new), Operand::Local(n), stride);
                self.store_row(item, to, 0, x.unwrap_or_default());
                self.write_place(*place, vec![Operand::Local(new), more]);
                vec![]
            }
            ListEdit::Insert => {
                let i = i
                    .and_then(|i| i.first().cloned())
                    .unwrap_or(Operand::I64(0));
                // `0..=n`: one past the last is the end.
                let (inside, at) = self.list_place(i, more.clone());
                let outside = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, inside));
                self.fault_if(
                    outside,
                    "`insert` puts an item at a place from 0 to the list's count".into(),
                    index.as_ref().map_or(e.range, |i| i.range),
                );
                let bytes = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Mul,
                        ValTy::I32,
                        more.clone(),
                        Operand::I32(stride as i32),
                    ),
                );
                let new = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::runtime::ALLOC.into()),
                    args: vec![bytes, Operand::I32(8)],
                    results: vec![new],
                });
                self.copy_rows(
                    Operand::Local(new),
                    Operand::Local(rows),
                    at.clone(),
                    stride,
                );
                let to = self.row_at(Operand::Local(new), at.clone(), stride);
                self.store_row(item, to.clone(), 0, x.unwrap_or_default());
                let after = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Sub, ValTy::I32, Operand::Local(n), at.clone()),
                );
                let from = self.row_at(Operand::Local(rows), at, stride);
                let past = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Add, ValTy::I32, to, Operand::I32(stride as i32)),
                );
                self.copy_rows(past, from, after, stride);
                self.write_place(*place, vec![Operand::Local(new), more]);
                vec![]
            }
            ListEdit::RemoveAt => {
                let i = i
                    .and_then(|i| i.first().cloned())
                    .unwrap_or(Operand::I64(-1));
                let out = self.opt_temps(item);
                let (inside, at) = self.list_place(i, Operand::Local(n));
                self.out.push(Vec::new());
                let row = self.row_at(Operand::Local(rows), at.clone(), stride);
                let vals = self.load_row(item, row.clone(), 0);
                self.opt_fill(item, &out, vals);
                let less = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Sub, ValTy::I32, Operand::Local(n), Operand::I32(1)),
                );
                let bytes = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Mul,
                        ValTy::I32,
                        less.clone(),
                        Operand::I32(stride as i32),
                    ),
                );
                let new = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::runtime::ALLOC.into()),
                    args: vec![bytes, Operand::I32(8)],
                    results: vec![new],
                });
                self.copy_rows(
                    Operand::Local(new),
                    Operand::Local(rows),
                    at.clone(),
                    stride,
                );
                let to = self.row_at(Operand::Local(new), at.clone(), stride);
                let after = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Sub, ValTy::I32, less.clone(), at),
                );
                let from = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Add, ValTy::I32, row, Operand::I32(stride as i32)),
                );
                self.copy_rows(to, from, after, stride);
                self.write_place(*place, vec![Operand::Local(new), less]);
                let then = self.out.pop().expect("the branch");
                self.emit_if(inside, then, vec![]);
                out.into_iter().map(Operand::Local).collect()
            }
        }
    }

    /// The type of what `place` holds.
    fn place_ty(&self, place: Place) -> Ty {
        match place {
            Place::Local(id) => self.body.local(id).ty,
            Place::Var(i) => self.layout.var(i).ty,
            Place::Host(_) => Ty::Error,
        }
    }

    /// A placed thing or a team where an entity is wanted: its lasting id, and the
    /// entity it names in this run, or one gone.
    #[inline(never)]
    fn expr_placed_entity(&mut self, p: &TE) -> Vec<Operand> {
        let v = self.expr(p);
        let id = self.temp(ValTy::I64);
        self.emit(Inst::Set(id, Expr::Op(v[0].clone())));
        let handle = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::VAR_FOUND.into()),
            args: vec![Operand::I64(task_rt::GONE), Operand::Local(id)],
            results: vec![handle],
        });
        // A setting's thing gone before the engine cleared the setting fails the run
        // naming the setting, as an unset one does [M1].
        if let TK::Setting(i) = p.kind
            && !self.layout.tool
            && !p.range.is_empty()
        {
            let gone = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I64,
                    Operand::Local(handle),
                    Operand::I64(task_rt::GONE),
                ),
            );
            let name = self.setting_name(i);
            self.fault_if(
                gone,
                format!("`{name}` points at a placed thing that is gone"),
                p.range,
            );
        }
        vec![Operand::Local(handle), Operand::Local(id)]
    }

    fn expr_body_of(&mut self, e: &TE) -> Vec<Operand> {
        let TK::BodyOf(p) = &e.kind else {
            unreachable!("`expr_body_of` lowers its own kind")
        };
        // A player is its peer, durable id and body: the body is the last two.
        let v = self.expr(p);
        let v = self.found_player(p.ty, v);
        v[v.len().saturating_sub(2)..].to_vec()
    }

    /// A player read from a var or a map is their id until their body is needed:
    /// then they are found as a kept player is (rung 9), once [A5]. Only in a mod
    /// whose vars keep players; elsewhere a player is always found already.
    fn found_player(&mut self, ty: Ty, v: Vec<Operand>) -> Vec<Operand> {
        if !self.names.keeps_players || !ty.is_narrowed() || v.len() != 5 {
            return v;
        }
        let ls: Vec<Local> = (0..5).map(|_| self.temp(ValTy::I64)).collect();
        for (l, x) in ls.iter().zip(v) {
            self.emit(Inst::Set(*l, Expr::Op(x)));
        }
        let unknown = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I64,
                Operand::Local(ls[3]),
                Operand::I64(0),
            ),
        );
        self.emit_if(
            unknown,
            vec![Inst::Call {
                callee: Callee::Func(task_rt::NARROWED_AGAIN.into()),
                args: vec![Operand::Local(ls[1]), Operand::Local(ls[2])],
                results: vec![ls[0], ls[3], ls[4]],
            }],
            vec![],
        );
        ls.into_iter().map(Operand::Local).collect()
    }

    fn expr_host_call_missing(&mut self, e: &TE) -> Vec<Operand> {
        let TK::HostCall {
            missing: Some(reason),
            ..
        } = &e.kind
        else {
            unreachable!("`expr_host_call_missing` lowers its own kind")
        };
        self.fault_if(Operand::I32(1), reason.clone(), e.range);
        let TK::HostCall { binding, .. } = &e.kind else {
            unreachable!("`expr_host_call_missing` lowers its own kind")
        };
        flat_result(e.ty, self.names.fails_of(*binding))
            .into_iter()
            .map(zero_of)
            .collect()
    }

    /// One end of a shape client code draws, as seven values: whether it is a socket
    /// (1) or a place (0); the place; the entity whose drawn model has the socket, and
    /// the socket's name (the key's name: `hand_r` of `@base:hand_r`). An end written
    /// `entity.socket(@k)` is that socket, found by the engine against the pose it
    /// draws, with no call here; any other is the place it works out to.
    fn draw_end(&mut self, a: &TE) -> Vec<Operand> {
        if let TK::HostCall {
            binding,
            receiver,
            args,
            missing: None,
        } = &a.kind
            && Some(*binding) == self.names.socket
            && let [key] = args.as_slice()
            && let TK::Asset(k) = &key.kind
        {
            let entity = self.expr(receiver);
            let name = k.rsplit_once(':').map_or(k.as_str(), |(_, n)| n);
            let len = name.len() as i32;
            let d = self.data(name.as_bytes().to_vec());
            let zero = Operand::F64(0f64.to_bits());
            return vec![
                Operand::I32(1),
                zero.clone(),
                zero.clone(),
                zero,
                entity[0].clone(),
                Operand::Data(d),
                Operand::I32(len),
            ];
        }
        let v = self.expr(a);
        vec![
            Operand::I32(0),
            v[0].clone(),
            v[1].clone(),
            v[2].clone(),
            Operand::I64(0),
            Operand::I32(0),
            Operand::I32(0),
        ]
    }

    fn expr_host_call(&mut self, e: &TE) -> Vec<Operand> {
        let TK::HostCall {
            binding,
            receiver,
            args,
            missing: None,
        } = &e.kind
        else {
            unreachable!("`expr_host_call` lowers its own kind")
        };
        // A call that can fail and its arguments are one nested run: when it
        // fails, what they did is undone with it, the run's frames put back as a
        // failed call of the mod's puts them [A2, open question 2 of rung 12].
        let fails = self.names.fails_of(*binding);
        let nested = (fails.is_some()
            && self.names.pure_of(*binding).is_none()
            && (self.works(receiver) || args.iter().any(|a| self.works(a))))
        .then(|| self.open_nested(true));
        let r = self.expr(receiver);
        if let Some(p) = self.names.pure_of(*binding) {
            return self.pure(p, r, args, e);
        }
        // A shape client code draws: each end is a place or a socket of a drawn
        // model, which the engine finds when it draws the frame [P6; rung 14].
        if let Some(ends) = self
            .names
            .draw_points
            .iter()
            .find(|(b, _)| b == binding)
            .map(|(_, ends)| ends.clone())
        {
            let mut flat_args = r;
            for (k, a) in args.iter().enumerate() {
                if ends.contains(&k) {
                    let end = self.draw_end(a);
                    flat_args.extend(end);
                } else {
                    flat_args.extend(self.expr(a));
                }
            }
            self.emit(Inst::HostCall {
                binding: *binding,
                args: flat_args,
                results: vec![],
            });
            return vec![];
        }
        let mut flat_args = self.found_player(receiver.ty, r);
        let sets = self
            .names
            .drag
            .iter()
            .find(|(b, _)| b == binding)
            .map(|(_, at)| *at);
        for (k, a) in args.iter().enumerate() {
            // A handle's `sets:` is a setting (the checker holds it so): its index.
            if Some(k) == sets
                && let TK::Setting(i) = a.kind
            {
                flat_args.push(Operand::I32(i as i32));
                continue;
            }
            flat_args.extend(self.expr(a));
        }
        // `world` and `realm` are the code's entity's [O8; reach].
        if self.names.here.contains(binding) {
            flat_args.push(Operand::Local(SELF_HANDLE));
        }
        // A client call the engine may refuse says so with its line [tier 1].
        if self.names.sited.contains(binding) {
            let pos = self.pos(e.range);
            self.sites.push(pos);
            flat_args.push(Operand::I32(self.sites.len() as i32 - 1));
            flat_args.push(Operand::Local(SELF_ID));
        }
        // A host function that can fail gives its status first [A1].
        let results: Vec<Local> = flat_result(e.ty, fails)
            .into_iter()
            .map(|t| self.temp(t))
            .collect();
        // The run's entity, for a binding that needs to know it (a fault's
        // subject, a sound's source).
        self.emit(Inst::HostCall {
            binding: *binding,
            args: flat_args,
            results: results.clone(),
        });
        let out: Vec<Operand> = results.into_iter().map(Operand::Local).collect();
        if let Some(saved) = nested {
            let ok = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I32, out[0].clone(), Operand::I32(-1)),
            );
            self.emit(Inst::RunEnd { ok });
            self.restore_if_failed(&out, saved);
        }
        out
    }

    /// A member of the host's the compiled code works out itself [B6]: a place's
    /// parts and steps, and a step to a block near, each axis drawn on its own.
    fn pure(&mut self, p: Pure, r: Vec<Operand>, args: &[TE], e: &TE) -> Vec<Operand> {
        match p {
            Pure::Nothing => vec![],
            Pure::Axis(k) => vec![r[k].clone()],
            Pure::Direction(d) => d
                .iter()
                .map(|&k| Operand::F64(f64::from(k).to_bits()))
                .collect(),
            Pure::Step(d) => (0..3)
                .map(|k| {
                    self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::Add, ValTy::I64, r[k].clone(), Operand::I64(d[k])),
                    )
                })
                .collect(),
            Pure::RandomOffset => {
                let n = self.expr(&args[0])[0].clone();
                let below = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, n.clone(), Operand::I64(0)),
                );
                self.fault_if(
                    below,
                    "`random_offset(within:)` was given a distance below 0".into(),
                    e.range,
                );
                let lo = self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), n.clone()),
                );
                (0..3)
                    .map(|k| {
                        let site = patina_host::fnv1a(
                            format!("{}@{}#{k}", self.body.qualified, e.range.start).as_bytes(),
                            patina_host::FNV_OFFSET,
                        );
                        let out = self.temp(ValTy::I64);
                        self.emit(Inst::HostOp {
                            op: HostOp::new(host_ops::RANDOM, vec![Imm::Int(site)]),
                            args: vec![lo.clone(), n.clone(), Operand::Local(SELF_ID)],
                            results: vec![out],
                        });
                        Operand::Local(out)
                    })
                    .collect()
            }
            Pure::AreaContains => {
                let at = self.expr(&args[0]);
                self.area_contains(&r, &at)
            }
            Pure::AreaBounds => {
                let mut out = vec![Operand::I32(0)];
                let ends = self.area_ends(&r);
                out.extend(ends.iter().map(|e| e.0.clone()));
                out.extend(ends.iter().map(|e| e.1.clone()));
                // The other shapes' values, unused by a box.
                out.extend((out.len()..r.len()).map(|_| Operand::I64(0)));
                out
            }
            Pure::AreaCells => self.area_cells(&r, e.ty.item().unwrap_or(Ty::Error), e.range),
            // Rounded down, then held as a whole number (saturating: a place past
            // the world's reach is no block anyone reads).
            Pure::FloorCell => (0..3)
                .map(|k| {
                    let down =
                        self.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, r[k].clone()));
                    self.set(ValTy::I64, Expr::Un(UnOp::F64ToI64, ValTy::F64, down))
                })
                .collect(),
            Pure::CellCentre => (0..3)
                .map(|k| {
                    let at = self.set(
                        ValTy::F64,
                        Expr::Un(UnOp::I64ToF64, ValTy::I64, r[k].clone()),
                    );
                    self.set(
                        ValTy::F64,
                        Expr::Bin(BinOp::Add, ValTy::F64, at, Operand::F64(0.5f64.to_bits())),
                    )
                })
                .collect(),
        }
    }

    /// The smaller and the larger of two whole numbers.
    fn ends(&mut self, a: Operand, b: Operand) -> (Operand, Operand) {
        let (lo, hi) = (self.temp(ValTy::I64), self.temp(ValTy::I64));
        let le = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LeS, ValTy::I64, a.clone(), b.clone()),
        );
        self.emit_if(
            le,
            vec![
                Inst::Set(lo, Expr::Op(a.clone())),
                Inst::Set(hi, Expr::Op(b.clone())),
            ],
            vec![Inst::Set(lo, Expr::Op(b)), Inst::Set(hi, Expr::Op(a))],
        );
        (Operand::Local(lo), Operand::Local(hi))
    }

    /// `a` when `cond` holds, else `b`: a whole number.
    fn pick(&mut self, cond: Operand, a: Operand, b: Operand) -> Operand {
        let t = self.temp(ValTy::I64);
        self.emit_if(
            cond,
            vec![Inst::Set(t, Expr::Op(a))],
            vec![Inst::Set(t, Expr::Op(b))],
        );
        Operand::Local(t)
    }

    /// `a` when `cond` holds, else `b`: a truth.
    fn pick32(&mut self, cond: Operand, a: Operand, b: Operand) -> Operand {
        let t = self.temp(ValTy::I32);
        self.emit_if(
            cond,
            vec![Inst::Set(t, Expr::Op(a))],
            vec![Inst::Set(t, Expr::Op(b))],
        );
        Operand::Local(t)
    }

    /// `v` held from `lo` to `hi`.
    fn clamp64(&mut self, v: Operand, lo: i64, hi: i64) -> Operand {
        let under = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, v.clone(), Operand::I64(lo)),
        );
        let v = self.pick(under, Operand::I64(lo), v);
        let over = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GtS, ValTy::I64, v.clone(), Operand::I64(hi)),
        );
        self.pick(over, Operand::I64(hi), v)
    }

    /// Whether area `r` is shape `case` ([`AREA_SPHERE`], [`AREA_COLUMN`]; 0 a box).
    fn area_is(&mut self, r: &[Operand], case: i32) -> Operand {
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I32, r[0].clone(), Operand::I32(case)),
        )
    }

    /// A sphere's or a column's radius, and a column's height, as the shapes take
    /// them: a radius from 0 to [`AREA_REACH`], a height from 1 [TIER-2 A6].
    fn area_sizes(&mut self, r: &[Operand]) -> (Operand, Operand, Operand) {
        let sphere = self.clamp64(r[AREA_AT[1] + 3].clone(), 0, AREA_REACH);
        let column = self.clamp64(r[AREA_AT[2] + 3].clone(), 0, AREA_REACH);
        let height = self.clamp64(r[AREA_AT[2] + 4].clone(), 1, AREA_REACH);
        (sphere, column, height)
    }

    /// Area `r`'s bounds: on each axis, the smaller end and the larger, whatever its
    /// shape [B6; areas; TIER-2 A6].
    fn area_ends(&mut self, r: &[Operand]) -> Vec<(Operand, Operand)> {
        let (is_sphere, is_column) = (self.area_is(r, AREA_SPHERE), self.area_is(r, AREA_COLUMN));
        let (radius, around, height) = self.area_sizes(r);
        let add = |me: &mut Self, a: Operand, b: Operand| {
            me.set(ValTy::I64, Expr::Bin(BinOp::Add, ValTy::I64, a, b))
        };
        let sub = |me: &mut Self, a: Operand, b: Operand| {
            me.set(ValTy::I64, Expr::Bin(BinOp::Sub, ValTy::I64, a, b))
        };
        (0..3)
            .map(|k| {
                let (blo, bhi) = self.ends(r[1 + k].clone(), r[4 + k].clone());
                let c = r[AREA_AT[1] + k].clone();
                let (slo, shi) = (
                    sub(self, c.clone(), radius.clone()),
                    add(self, c, radius.clone()),
                );
                let base = r[AREA_AT[2] + k].clone();
                let (clo, chi) = if k == 1 {
                    let top = add(self, base.clone(), height.clone());
                    (base, sub(self, top, Operand::I64(1)))
                } else {
                    (
                        sub(self, base.clone(), around.clone()),
                        add(self, base, around.clone()),
                    )
                };
                let lo = self.pick(is_column.clone(), clo, blo);
                let lo = self.pick(is_sphere.clone(), slo, lo);
                let hi = self.pick(is_column.clone(), chi, bhi);
                let hi = self.pick(is_sphere.clone(), shi, hi);
                (lo, hi)
            })
            .collect()
    }

    /// Whether area `r` (its case, then each shape's values) holds place `at`: within
    /// its bounds and, for a sphere, no further from its centre than its radius
    /// (`dx² + dy² + dz² <= r²`), for a column, from its axis (`dx² + dz² <= r²`)
    /// [B6; areas; TIER-2 A6].
    fn area_contains(&mut self, r: &[Operand], at: &[Operand]) -> Vec<Operand> {
        let ends = self.area_ends(r);
        self.area_holds(r, &ends, at)
    }

    /// [`Self::area_contains`] with the bounds worked out already.
    fn area_holds(
        &mut self,
        r: &[Operand],
        ends: &[(Operand, Operand)],
        at: &[Operand],
    ) -> Vec<Operand> {
        let le = |me: &mut Self, a: &Operand, b: &Operand| {
            me.set(
                ValTy::I32,
                Expr::Bin(BinOp::LeS, ValTy::I64, a.clone(), b.clone()),
            )
        };
        let and = |me: &mut Self, a: Operand, b: Operand| {
            me.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, a, b))
        };
        let mut inside = Operand::I32(1);
        for k in 0..3 {
            let (lo, hi) = (&ends[k].0, &ends[k].1);
            let (a, b) = (le(self, lo, &at[k]), le(self, &at[k], hi));
            let axis = and(self, a, b);
            inside = and(self, inside, axis);
        }
        let shape = self.area_shape(r);
        let held = self.shape_holds(r, &shape, at);
        vec![and(self, inside, held)]
    }

    /// What testing a cell against area `r`'s shape needs, worked out once: whether
    /// it is a sphere or a column, and the square of each radius as it is taken.
    fn area_shape(&mut self, r: &[Operand]) -> [Operand; 4] {
        let (radius, around, _) = self.area_sizes(r);
        let sq = |me: &mut Self, v: Operand| {
            me.set(ValTy::I64, Expr::Bin(BinOp::Mul, ValTy::I64, v.clone(), v))
        };
        let (r2, a2) = (sq(self, radius), sq(self, around));
        let (is_sphere, is_column) = (self.area_is(r, AREA_SPHERE), self.area_is(r, AREA_COLUMN));
        [is_sphere, is_column, r2, a2]
    }

    /// Whether area `r` of `shape` ([`Self::area_shape`]) holds `at`, a cell within
    /// its bounds: a box each one, a sphere those no further from its centre than its
    /// radius (`dx² + dy² + dz² <= r²`), a column those no further from its axis
    /// (`dx² + dz² <= r²`). Within the bounds every offset is at most
    /// [`AREA_REACH`], so the squares can't wrap.
    fn shape_holds(&mut self, r: &[Operand], shape: &[Operand; 4], at: &[Operand]) -> Operand {
        let [is_sphere, is_column, r2, a2] = shape.clone();
        let held = self.temp(ValTy::I32);
        self.emit(Inst::Set(held, Expr::Op(Operand::I32(1))));
        let test = |me: &mut Self, centre: usize, axes: &[usize], r2: Operand, is: Operand| {
            me.out.push(Vec::new());
            let mut sum = Operand::I64(0);
            for &k in axes {
                let d = me.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Sub, ValTy::I64, at[k].clone(), r[centre + k].clone()),
                );
                let d2 = me.set(ValTy::I64, Expr::Bin(BinOp::Mul, ValTy::I64, d.clone(), d));
                sum = me.set(ValTy::I64, Expr::Bin(BinOp::Add, ValTy::I64, sum, d2));
            }
            me.emit(Inst::Set(held, Expr::Bin(BinOp::LeS, ValTy::I64, sum, r2)));
            let body = me.out.pop().expect("the shape's test");
            me.emit_if(is, body, Vec::new());
        };
        test(self, AREA_AT[1], &[0, 1, 2], r2, is_sphere);
        test(self, AREA_AT[2], &[0, 2], a2, is_column);
        Operand::Local(held)
    }

    /// Area `r`'s cells as a list in this run's memory, from its smaller corner:
    /// along `x`, then `z`, then up `y`. One with more than [`AREA_CELLS`] fails the
    /// run [B6; areas].
    fn area_cells(&mut self, r: &[Operand], item: Ty, at: TextRange) -> Vec<Operand> {
        let ends = self.area_ends(r);
        // Each axis' width. A span past the cap is refused before the product,
        // which then can't wrap; the larger end less the smaller, unsigned, is the
        // span whatever the ends are.
        let mut big = Operand::I32(0);
        let mut width = Vec::new();
        for (lo, hi) in &ends {
            let span = self.set(
                ValTy::I64,
                Expr::Bin(BinOp::Sub, ValTy::I64, hi.clone(), lo.clone()),
            );
            let over = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::GeU,
                    ValTy::I64,
                    span.clone(),
                    Operand::I64(AREA_CELLS),
                ),
            );
            big = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, big, over));
            width.push(self.set(
                ValTy::I64,
                Expr::Bin(BinOp::Add, ValTy::I64, span, Operand::I64(1)),
            ));
        }
        let xz = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Mul, ValTy::I64, width[0].clone(), width[2].clone()),
        );
        let n = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Mul, ValTy::I64, xz.clone(), width[1].clone()),
        );
        let over = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtU, ValTy::I64, Operand::I64(AREA_CELLS), n.clone()),
        );
        let big = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, big, over));
        self.fault_if(
            big,
            format!("an area's `cells` lists at most {AREA_CELLS} cells, and this area holds more"),
            at,
        );
        let stride = list_stride(item) as i32;
        let n32 = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, n.clone()));
        let bytes = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Mul, ValTy::I32, n32.clone(), Operand::I32(stride)),
        );
        let rows = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![bytes, Operand::I32(8)],
            results: vec![rows],
        });
        let count = self.temp(ValTy::I32);
        self.emit(Inst::Set(count, Expr::Op(Operand::I32(0))));
        // A box holds each cell of its bounds; a sphere or a column, those it
        // tests in. One loop each, so a box's cells cost no test.
        let shape = self.area_shape(r);
        let boxy = self.area_is(r, 0);
        let lists: Vec<Vec<Inst>> = [false, true]
            .into_iter()
            .map(|tested| {
                self.out.push(Vec::new());
                let (i, row) = (self.temp(ValTy::I64), self.temp(ValTy::I32));
                self.emit(Inst::Set(i, Expr::Op(Operand::I64(0))));
                self.emit(Inst::Set(row, Expr::Op(Operand::Local(rows))));
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I64, Operand::Local(i), n.clone()),
                );
                self.emit(Inst::BrIf(done, 1));
                let along = |me: &mut Self, v: Operand, w: &Operand, lo: &Operand| {
                    let off = me.set(ValTy::I64, Expr::Bin(BinOp::RemU, ValTy::I64, v, w.clone()));
                    me.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::Add, ValTy::I64, lo.clone(), off),
                    )
                };
                let x = along(self, Operand::Local(i), &width[0], &ends[0].0);
                let rest = self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::DivU, ValTy::I64, Operand::Local(i), width[0].clone()),
                );
                let z = along(self, rest, &width[2], &ends[2].0);
                let up = self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::DivU, ValTy::I64, Operand::Local(i), xz.clone()),
                );
                let y = self.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Add, ValTy::I64, ends[1].0.clone(), up),
                );
                let held =
                    tested.then(|| self.shape_holds(r, &shape, &[x.clone(), y.clone(), z.clone()]));
                self.out.push(Vec::new());
                self.store_row(item, Operand::Local(row), 0, vec![x, y, z]);
                self.emit(Inst::Set(
                    row,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(row),
                        Operand::I32(stride),
                    ),
                ));
                self.emit(Inst::Set(
                    count,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(count),
                        Operand::I32(1),
                    ),
                ));
                let store = self.out.pop().expect("the cell's store");
                match held {
                    Some(held) => self.emit_if(held, store, Vec::new()),
                    None => self.emit_all(store),
                }
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(i), Operand::I64(1)),
                ));
                self.loop_end();
                self.out.pop().expect("the loop's list")
            })
            .collect();
        let mut lists = lists.into_iter();
        let (plain, tested) = (lists.next().unwrap(), lists.next().unwrap());
        self.emit_if(boxy, plain, tested);
        let _ = n32;
        vec![Operand::Local(rows), Operand::Local(count)]
    }

    fn expr_call_waits(&mut self, e: &TE) -> Vec<Operand> {
        let (TK::Call { waits: Some(_), .. } | TK::RemoteCall { waits: Some(_), .. }) = &e.kind
        else {
            unreachable!("`expr_call_waits` lowers its own kind")
        };
        self.emit(Inst::Trap);
        flat(e.ty).into_iter().map(zero_of).collect()
    }

    fn expr_call(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Call {
            qualified,
            args,
            fails,
            ..
        } = &e.kind
        else {
            unreachable!("`expr_call` lowers its own kind")
        };
        // A call that can fail and its arguments are one nested run [A2, open
        // question 2 of rung 12].
        let opened =
            (fails.is_some() && args.iter().any(|a| self.works(a))).then(|| self.open_nested(true));
        let mut flat_args = vec![
            Operand::Local(CTX),
            Operand::Local(SELF_HANDLE),
            Operand::Local(SELF_ID),
        ];
        for a in args {
            flat_args.extend(self.expr(a));
        }
        self.call_fn_in(
            Callee::Func(qualified.clone()),
            flat_args,
            e.ty,
            *fails,
            true,
            opened,
        )
    }

    fn expr_remote_call(&mut self, e: &TE) -> Vec<Operand> {
        if let Some(read) = self.bulk_value(e) {
            return read;
        }
        let TK::RemoteCall {
            entity,
            qualified,
            args,
            fails,
            ..
        } = &e.kind
        else {
            unreachable!("`expr_remote_call` lowers its own kind")
        };
        // A call that can fail and its arguments are one nested run [A2, open
        // question 2 of rung 12]: what the arguments did to this run's frames is
        // put back when it fails.
        let opened = (fails.is_some()
            && (self.works(entity) || args.iter().any(|a| self.works(a))))
        .then(|| self.open_nested(true));
        let mut flat_args = self.expr(entity);
        // The entity it is called on, which the guard compares with the run's own:
        // none for a dependency's `extend` of a value other than an entity's, whose
        // receiver goes as its bytes (X4 batch).
        let on = match flat(entity.ty).first() {
            Some(ValTy::I64) => flat_args[0].clone(),
            _ => Operand::I64(0),
        };
        for a in args {
            flat_args.extend(self.expr(a));
        }
        // A frame is this run's copy of its entity's parts, and the callee works on
        // copies of its own. Across the call the host is the one truth: the run's
        // frames go back to it first (outside the callee's nested run, so a failed
        // call undoes only the callee), and are read again once the call, and the
        // nested run of one that can fail, has ended. A call chain that comes back
        // to this run's entity then sees its changes and loses none. A callee that
        // cannot come back (it is called on another entity, and its code stays
        // there or reaches only units this run holds no frame of) needs
        // neither: its guard says which, from the frame table when it reaches
        // further.
        let mut guard_args = vec![Operand::Local(SELF_HANDLE), on];
        if self.names.framed_guards.contains(qualified) {
            guard_args.insert(0, Operand::Local(CTX));
        }
        let guarded = self.frames_guard(crate::remote_guard(qualified), guard_args);
        let out = self.call_fn_in(
            Callee::Func(crate::remote_entry(qualified)),
            flat_args,
            e.ty,
            *fails,
            false,
            opened,
        );
        self.frames_unguard(guarded);
        if let Some(saved) = opened {
            self.restore_if_failed(&out, saved);
        }
        out
    }

    /// Ask `guard` whether the call that follows needs the run's frames written
    /// back before it and read again after; write them back if so. The answer, for
    /// [`Self::frames_unguard`] after the call.
    fn frames_guard(&mut self, guard: String, args: Vec<Operand>) -> Local {
        let needed = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(guard),
            args,
            results: vec![needed],
        });
        self.emit_if(
            Operand::Local(needed),
            vec![Inst::Call {
                callee: Callee::Func(crate::FLUSH_FRAMES.into()),
                args: vec![Operand::Local(CTX)],
                results: vec![],
            }],
            vec![],
        );
        needed
    }

    fn frames_unguard(&mut self, needed: Local) {
        self.emit_if(
            Operand::Local(needed),
            vec![Inst::Call {
                callee: Callee::Func(crate::RELOAD_FRAMES.into()),
                args: vec![Operand::Local(CTX)],
                results: vec![],
            }],
            vec![],
        );
    }

    /// `random(in: a..b)`: a draw from the world's seed, named by the call's place
    /// in the mod's code so two calls never draw alike [T4]. A range whose end is
    /// below its start has nothing in it, and the run fails.
    fn expr_random(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Random { low, high } = &e.kind else {
            unreachable!("`expr_random` lowers its own kind")
        };
        let lo = self.expr(low)[0].clone();
        let hi = self.expr(high)[0].clone();
        let empty = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, hi.clone(), lo.clone()),
        );
        self.fault_if(
            empty,
            "`random(in:)` was given a range whose end is below its start: nothing is in it".into(),
            e.range,
        );
        let out = self.temp(ValTy::I64);
        // A brush draws from the stroke's seed and the position, the same on every
        // machine, so the preview is the result [E2, E3].
        if self.layout.tool
            && let Some(random) = self.names.tool_random.clone()
        {
            self.emit(Inst::Call {
                callee: Callee::Func(random),
                args: vec![lo, hi],
                results: vec![out],
            });
            return vec![Operand::Local(out)];
        }
        let site = patina_host::fnv1a(
            format!("{}@{}", self.body.qualified, e.range.start).as_bytes(),
            patina_host::FNV_OFFSET,
        );
        self.emit(Inst::HostOp {
            op: HostOp::new(host_ops::RANDOM, vec![Imm::Int(site)]),
            args: vec![lo, hi, Operand::Local(SELF_ID)],
            results: vec![out],
        });
        vec![Operand::Local(out)]
    }

    /// `a == b` (or `!=`) of two values of the tool's value type in a tool's code
    /// (two blocks in Manifold's brush): the same value, or the same type the tool
    /// gave both [B6; rung 16].
    fn tool_value_eq(&mut self, eq: bool, a: &[Operand], b: &[Operand]) -> Operand {
        let i32_op = |o, x: &Operand, y: &Operand| Expr::Bin(o, ValTy::I32, x.clone(), y.clone());
        let value = self.set(ValTy::I32, i32_op(BinOp::Eq, &a[0], &b[0]));
        let ty = self.set(ValTy::I32, i32_op(BinOp::Eq, &a[1], &b[1]));
        let typed = self.set(
            ValTy::I32,
            i32_op(BinOp::Ne, &a[1], &Operand::I32(crate::TOOL_NO_TYPE)),
        );
        let ty = self.set(ValTy::I32, i32_op(BinOp::And, &ty, &typed));
        let same = self.set(ValTy::I32, i32_op(BinOp::Or, &value, &ty));
        if eq {
            same
        } else {
            self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, same))
        }
    }

    fn expr_mint(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Mint {
            kind: _,
            count,
            reason,
        } = &e.kind
        else {
            unreachable!("`expr_mint` lowers its own kind")
        };
        let n = self.expr(count);
        let r = self.expr(reason);
        let neg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, n[0].clone(), Operand::I64(0)),
        );
        self.fault_if(neg, "`mint` can't make a negative amount".into(), e.range);
        let held = self.temp(ValTy::I32);
        let mut args = vec![n[0].clone()];
        args.extend(r);
        let kind = self.conserved_name(e.ty);
        self.emit(Inst::Conserved {
            op: ConservedOp::Mint { kind },
            args,
            results: vec![held],
        });
        vec![Operand::Local(held)]
    }

    fn expr_conserved_var(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ConservedVar { op, name, args, .. } = &e.kind else {
            unreachable!("`expr_amount_var` lowers its own kind")
        };
        let (unit, var) = (self.unit.to_string(), name.clone());
        let vals: Vec<Vec<Operand>> = args.iter().map(|a| self.expr(a)).collect();
        let id = Operand::Local(SELF_ID);
        match op {
            ConservedUse::Merge => {
                self.emit(Inst::Conserved {
                    op: ConservedOp::Put { unit, var },
                    args: vec![id, vals[0][0].clone()],
                    results: vec![],
                });
                vec![]
            }
            ConservedUse::Split => {
                let n = vals[0][0].clone();
                self.negative_count(n.clone(), e.range);
                let (s, h) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                self.emit(Inst::Conserved {
                    op: ConservedOp::Take { unit, var },
                    args: vec![id, n],
                    results: vec![s, h],
                });
                vec![Operand::Local(s), Operand::Local(h)]
            }
            ConservedUse::Value => {
                let v = self.temp(ValTy::I64);
                self.emit(Inst::Conserved {
                    op: ConservedOp::ValueOf { unit, var },
                    args: vec![id],
                    results: vec![v],
                });
                vec![Operand::Local(v)]
            }
            ConservedUse::Burn => {
                // The cell's whole value, taken and burned.
                let (s, h) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                let all = self.temp(ValTy::I64);
                self.emit(Inst::Conserved {
                    op: ConservedOp::ValueOf {
                        unit: unit.clone(),
                        var: var.clone(),
                    },
                    args: vec![id.clone()],
                    results: vec![all],
                });
                self.emit(Inst::Conserved {
                    op: ConservedOp::Take { unit, var },
                    args: vec![id, Operand::Local(all)],
                    results: vec![s, h],
                });
                let mut a = vec![Operand::Local(h)];
                a.extend(vals[0].clone());
                self.emit(Inst::Conserved {
                    op: ConservedOp::Burn,
                    args: a,
                    results: vec![],
                });
                vec![]
            }
        }
    }

    /// A stack local's count after a split or a merge: its kept count, the last of
    /// its values, changed by `n` [A6]. A stack that is no local is a value used
    /// once, whose count nothing reads again.
    fn stack_count_by(&mut self, target: &TE, op: BinOp, n: Operand) {
        if let TK::Local(id) = &target.kind
            && let Some(&count) = self.slots[id.0 as usize].get(3)
        {
            self.emit(Inst::Set(
                count,
                Expr::Bin(op, ValTy::I64, Operand::Local(count), n),
            ));
        }
    }

    fn expr_conserved_held(&mut self, e: &TE) -> Vec<Operand> {
        let TK::ConservedHeld { op, target, args } = &e.kind else {
            unreachable!("`expr_amount_held` lowers its own kind")
        };
        let t = self.expr(target);
        let vals: Vec<Vec<Operand>> = args.iter().map(|a| self.expr(a)).collect();
        match op {
            ConservedUse::Merge => {
                self.emit(Inst::Conserved {
                    op: ConservedOp::Merge,
                    args: vec![t[0].clone(), vals[0][0].clone()],
                    results: vec![],
                });
                // A stack keeps its count beside its held value: the one merged
                // into holds both counts now [A6].
                if target.ty.is_unique_host() {
                    self.stack_count_by(target, BinOp::Add, vals[0][3].clone());
                }
                vec![]
            }
            ConservedUse::Split => {
                // A value the run holds can't be busy: the one way a split of it
                // fails is asking for more than it holds, and that ends the run at
                // the line, saying both (Q1).
                let n = vals[0][0].clone();
                self.negative_count(n.clone(), e.range);
                let (s, h) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                self.emit(Inst::Conserved {
                    op: ConservedOp::Split,
                    args: vec![t[0].clone(), n.clone()],
                    results: vec![s, h],
                });
                let failed = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Ne, ValTy::I32, Operand::Local(s), Operand::I32(-1)),
                );
                self.out.push(Vec::new());
                let have = self.temp(ValTy::I64);
                self.emit(Inst::Conserved {
                    op: ConservedOp::HeldValue,
                    args: vec![t[0].clone()],
                    results: vec![have],
                });
                let who = match &target.kind {
                    TK::Local(id) => format!("`{}`", self.body.local(*id).name),
                    _ => "it".to_string(),
                };
                let units = match e.ty {
                    Ty::Conserved(a) => self.names.conserved.get(a as usize).cloned(),
                    t if t.is_unique_host() => Some(t.count_word()),
                    _ => None,
                }
                .map_or(String::new(), |n| n.to_lowercase());
                let pieces = vec![
                    self.words(&format!("{who} holds ")),
                    self.int_text(Operand::Local(have)),
                    self.words(&format!(" {units} and can't give ")),
                    self.int_text(n.clone()),
                    self.words("."),
                ];
                let text = self.text_of(pieces);
                let pos = self.pos(e.range);
                self.sites.push(pos);
                let site = self.sites.len() as u32 - 1;
                self.emit(Inst::Fault {
                    site,
                    reason: format!("{who} holds fewer {units} than it is asked to give"),
                    subject: Some(Operand::Local(SELF_ID)),
                    text: Some([text[0].clone(), text[1].clone()]),
                });
                let short = self.out.pop().expect("the branch");
                self.emit_if(failed, short, vec![]);
                // A stack's new value is the held one, its kind and the count
                // split off; the stack it came from holds that many fewer [A6].
                if target.ty.is_unique_host() {
                    self.stack_count_by(target, BinOp::Sub, n.clone());
                    return vec![Operand::Local(h), t[1].clone(), t[2].clone(), n];
                }
                vec![Operand::Local(h)]
            }
            ConservedUse::Burn => {
                let mut a = vec![t[0].clone()];
                a.extend(vals[0].clone());
                self.emit(Inst::Conserved {
                    op: ConservedOp::Burn,
                    args: a,
                    results: vec![],
                });
                vec![]
            }
            ConservedUse::Value => vec![self.held_value(t[0].clone())],
        }
    }

    fn expr_try(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Try(x) = &e.kind else {
            unreachable!("`expr_try` lowers its own kind")
        };
        let v = self.expr(x);
        let failed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
        );
        // The failure goes up as it came, with the values it carries: the
        // function fails with the same error [A1, A3].
        let n = flat(x.ty).len();
        let mut out = vec![v[0].clone()];
        out.extend(flat(self.ret).into_iter().map(zero_of));
        out.extend(v[1 + n..].iter().cloned());
        // Its `defer`s run on the way out, as for a `fail` [H5].
        if self.has_defers() {
            self.out.push(Vec::new());
            let kept = self.unwind(out);
            self.emit(Inst::Return(kept));
            let then = self.out.pop().expect("the failure's way out");
            self.emit_if(failed, then, vec![]);
            return v[1..1 + n].to_vec();
        }
        self.emit_if(failed, vec![Inst::Return(out)], vec![]);
        v[1..1 + n].to_vec()
    }

    fn expr_or_else(&mut self, e: &TE) -> Vec<Operand> {
        let TK::OrElse { value, default } = &e.kind else {
            unreachable!("`expr_or_else` lowers its own kind")
        };
        let v = self.expr(value);
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let failed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
        );
        self.out.push(Vec::new());
        let d = self.expr(default);
        for (o, x) in outs.iter().zip(d) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        let then = self.out.pop().expect("the branch");
        let otherwise = outs
            .iter()
            .zip(v[1..].iter())
            .map(|(o, x)| Inst::Set(*o, Expr::Op(x.clone())))
            .collect();
        self.emit_if(failed, then, otherwise);
        outs.into_iter().map(Operand::Local).collect()
    }

    fn expr_or_exit(&mut self, e: &TE) -> Vec<Operand> {
        let TK::OrExit { value, exit } = &e.kind else {
            unreachable!("`expr_or_exit` lowers its own kind")
        };
        let v = self.expr(value);
        let failed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
        );
        let then = self.statements(std::slice::from_ref(exit));
        self.emit_if(failed, then, vec![]);
        // The success alone: what a failure carries is the way out's to drop.
        let n = flat(value.ty).len();
        v[1..1 + n].to_vec()
    }

    fn expr_match(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Match { scrutinee, arms } = &e.kind else {
            unreachable!("`expr_match` lowers its own kind")
        };
        let v = self.expr(scrutinee);
        let optional = Self::optional_subject(scrutinee);
        let (sel, rest) = self.match_subject_of(
            scrutinee.ty,
            v.clone(),
            arms,
            optional,
            self.failing_subject(scrutinee),
        );
        let inside = self.inside(scrutinee, v);
        let values = Self::arm_values(scrutinee, &rest, &inside);
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        if arms
            .iter()
            .any(|a| a.guard.is_some() || !a.binds.is_empty())
        {
            self.match_guarded(arms, &sel, &values, &outs, optional);
            return outs.into_iter().map(Operand::Local).collect();
        }
        // Arms in order, each an `if` around the ones after it.
        let mut chain: Vec<Inst> = Vec::new();
        for arm in arms.iter().rev() {
            let body = self.match_arm(arm, &values, &outs);
            chain = self.match_chain(&arm.pat, &sel, body, chain, optional);
        }
        self.emit_all(chain);
        outs.into_iter().map(Operand::Local).collect()
    }

    /// One arm of a `match`: its code, the `match`'s value going to `outs`. An arm
    /// is a block: a `defer` in it runs when the arm ends, after the arm's value
    /// is worked out (call B).
    fn match_arm(
        &mut self,
        arm: &patina_sema::thir::Arm,
        values: &ArmValues,
        outs: &[Local],
    ) -> Vec<Inst> {
        self.out.push(Vec::new());
        self.open_block();
        self.match_binds(&arm.pat, values);
        for s in &arm.stmts {
            self.stmt(s);
        }
        if let Some(val) = &arm.value {
            let x = self.expr(val);
            self.set_all(outs, x);
        }
        self.close_block();
        self.out.pop().expect("the arm")
    }

    /// A `match` with a `where` on an arm: the arms in order, each tried while none
    /// has been taken (`taken`), so an arm whose condition fails goes on to the next
    /// with no arm's code written twice. A match with no `where` is the chain of
    /// [`Self::expr_match`], unchanged.
    fn match_guarded(
        &mut self,
        arms: &[patina_sema::thir::Arm],
        sel: &Operand,
        values: &ArmValues,
        outs: &[Local],
        optional: bool,
    ) {
        let taken = self.temp(ValTy::I32);
        self.emit(Inst::Set(taken, Expr::Op(Operand::I32(0))));
        for arm in arms {
            let body = self.match_arm_guarded(arm, values, outs, taken);
            let tried = self.match_chain(&arm.pat, sel, body, Vec::new(), optional);
            let open = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(taken),
                    Operand::I32(0),
                ),
            );
            self.emit_if(open, tried, vec![]);
        }
    }

    /// One arm of a guarded `match`: its names, its condition, and when that holds
    /// (or it has none) the arm is taken and its code runs, in a block of its own.
    fn match_arm_guarded(
        &mut self,
        arm: &patina_sema::thir::Arm,
        values: &ArmValues,
        outs: &[Local],
        taken: Local,
    ) -> Vec<Inst> {
        self.out.push(Vec::new());
        self.open_block();
        self.match_binds(&arm.pat, values);
        // A nested pattern's names, then its tests and the `where` [C18].
        for s in &arm.binds {
            self.stmt(s);
        }
        let holds = arm.guard.as_ref().map(|g| self.expr(g)[0].clone());
        self.out.push(Vec::new());
        self.open_block();
        self.emit(Inst::Set(taken, Expr::Op(Operand::I32(1))));
        for s in &arm.stmts {
            self.stmt(s);
        }
        if let Some(val) = &arm.value {
            let x = self.expr(val);
            self.set_all(outs, x);
        }
        self.close_block();
        let code = self.out.pop().expect("the arm's code");
        match holds {
            Some(h) => self.emit_if(h, code, vec![]),
            None => self.emit_all(code),
        }
        self.close_block();
        self.out.pop().expect("the arm")
    }

    /// `if status is the arm's { body } else { chain }`: an arm in front of the
    /// arms after it.
    fn match_chain(
        &mut self,
        pat: &Pat,
        status: &Operand,
        body: Vec<Inst>,
        chain: Vec<Inst>,
        optional: bool,
    ) -> Vec<Inst> {
        let want = match pat {
            Pat::Ok(_) => -1,
            Pat::Case(c) | Pat::CaseOf { case: c, .. } => i32::from(*c),
            Pat::Narrowed(_) => 0,
            Pat::None => NONE_ARM,
            // Any value that is there [C18, dec:235].
            Pat::Bind(_) if optional => {
                let t = self.temp(ValTy::I32);
                return vec![
                    Inst::Set(
                        t,
                        Expr::Bin(
                            BinOp::Ne,
                            ValTy::I32,
                            status.clone(),
                            Operand::I32(NONE_ARM),
                        ),
                    ),
                    Inst::If {
                        cond: Operand::Local(t),
                        then: body,
                        otherwise: chain,
                    },
                ];
            }
            Pat::Bind(_) | Pat::Else => return body,
        };
        let t = self.temp(ValTy::I32);
        vec![
            Inst::Set(
                t,
                Expr::Bin(BinOp::Eq, ValTy::I32, status.clone(), Operand::I32(want)),
            ),
            Inst::If {
                cond: Operand::Local(t),
                then: body,
                otherwise: chain,
            },
        ]
    }

    fn expr_if(&mut self, e: &TE) -> Vec<Operand> {
        let TK::If {
            cond,
            then,
            then_value,
            otherwise,
            else_value,
        } = &e.kind
        else {
            unreachable!("`expr_if` lowers its own kind")
        };
        let c = self.expr(cond);
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        // Each branch is a block: a `defer` in it runs when the branch
        // ends, after the branch's value is worked out (call B).
        self.out.push(Vec::new());
        self.open_block();
        for s in then {
            self.stmt(s);
        }
        let v = self.expr(then_value);
        for (o, x) in outs.iter().zip(v) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        self.close_block();
        let then_code = self.out.pop().expect("the branch");
        self.out.push(Vec::new());
        self.open_block();
        for s in otherwise {
            self.stmt(s);
        }
        let v = self.expr(else_value);
        for (o, x) in outs.iter().zip(v) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        self.close_block();
        let else_code = self.out.pop().expect("the branch");
        self.emit_if(c[0].clone(), then_code, else_code);
        outs.into_iter().map(Operand::Local).collect()
    }

    fn expr_opt_chain(&mut self, e: &TE) -> Vec<Operand> {
        let TK::OptChain { value, local, then } = &e.kind else {
            unreachable!("`expr_opt_chain` lowers its own kind")
        };
        let v = self.expr(value);
        let some = self.is_some(value.ty, &v);
        let v = self.unwrap_opt(value.ty, v);
        // A chain that gives a value gives `none` unless the value is there [F11].
        let out = match e.ty {
            Ty::Opt(inner) => self.opt_temps(*inner),
            _ => Vec::new(),
        };
        self.out.push(Vec::new());
        self.bind(*local, v);
        let got = self.expr(then);
        if let Ty::Opt(inner) = e.ty {
            if then.ty == e.ty {
                for (o, x) in out.iter().zip(got) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
            } else {
                self.opt_fill(*inner, &out, got);
            }
        }
        let t = self.out.pop().expect("the branch");
        self.emit_if(some, t, vec![]);
        out.into_iter().map(Operand::Local).collect()
    }

    /// A node of the host's own: the code its declaration says
    /// ([`patina_sema::thir::NodeLowering`]).
    #[inline(never)]
    fn expr_host(&mut self, h: &patina_sema::thir::HostExpr, ty: Ty) -> Vec<Operand> {
        let mut args = Vec::new();
        for (i, a) in h.args.iter().enumerate() {
            if let patina_sema::thir::NodeLowering::Call {
                carrier_at: Some(at),
            } = h.node.lowering
                && usize::from(at) == i
            {
                args.push(Operand::Local(SELF_HANDLE));
                args.push(Operand::Local(SELF_ID));
            }
            args.extend(self.expr(a));
        }
        self.host_node(h, &args, ty)
    }

    /// What host node `h` lowers to, its args' values `args` worked out (the run's
    /// carrier among them where its lowering takes it), giving a value of type `ty`.
    fn host_node(
        &mut self,
        h: &patina_sema::thir::HostExpr,
        args: &[Operand],
        ty: Ty,
    ) -> Vec<Operand> {
        use patina_sema::thir::{HostImm, NodeLowering};
        match h.node.lowering {
            // The carrier by its lasting id: nothing to compute [base-lib-4].
            NodeLowering::CarrierId => vec![Operand::Local(SELF_ID)],
            NodeLowering::Op => {
                let results: Vec<Local> = flat(ty).into_iter().map(|t| self.temp(t)).collect();
                let imm = h
                    .imm
                    .iter()
                    .map(|i| match i {
                        HostImm::Int(n) => Imm::Int(*n),
                        HostImm::Text(t) => Imm::Text(t.clone()),
                    })
                    .collect();
                self.emit(Inst::HostOp {
                    op: HostOp::new(h.node.name, imm),
                    args: args.to_vec(),
                    results: results.clone(),
                });
                results.into_iter().map(Operand::Local).collect()
            }
            // The backend's own code, written here [`crate::inline`].
            NodeLowering::Inline => {
                let lowered = self
                    .names
                    .inline
                    .get()
                    .and_then(|l| l.lower(h, args, ty, &mut *self));
                match lowered {
                    Some(v) => v,
                    None => {
                        self.emit(Inst::Trap);
                        flat(ty).into_iter().map(zero_of).collect()
                    }
                }
            }
            NodeLowering::Call { carrier_at } => {
                // The carrier goes last when no arg comes after it.
                let mut args = args.to_vec();
                if carrier_at.is_some_and(|at| usize::from(at) >= h.args.len()) {
                    args.push(Operand::Local(SELF_HANDLE));
                    args.push(Operand::Local(SELF_ID));
                }
                let results: Vec<Local> = flat(ty).into_iter().map(|t| self.temp(t)).collect();
                self.emit(Inst::Call {
                    callee: Callee::Func(h.text(0).unwrap_or_default().to_string()),
                    args,
                    results: results.clone(),
                });
                results.into_iter().map(Operand::Local).collect()
            }
        }
    }

    #[inline(never)]
    fn expr_enum_name(&mut self, e: &TE) -> Vec<Operand> {
        let TK::EnumName(x) = &e.kind else {
            unreachable!("`expr_enum_name` lowers its own kind")
        };
        let v = self.expr(x);
        let names: Vec<String> = match x.ty {
            Ty::Enum(en) => {
                let e = self.names.enums.get(en as usize);
                e.map(|(_, cases)| cases.clone()).unwrap_or_default()
            }
            // Its case is its first cell, as a plain enum's value is ([`TK::CaseIs`]).
            Ty::Payload(p) => p.cases.iter().map(|(c, _)| c.clone()).collect(),
            _ => return vec![Operand::I32(0), Operand::I32(0)],
        };
        let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(ptr, Expr::Op(Operand::I32(0))));
        self.emit(Inst::Set(len, Expr::Op(Operand::I32(0))));
        // Text for each reader: each case's name is a message of the catalog, so it
        // is translated as any text the mod writes [C11; screens-text-1].
        let form = (e.ty == Ty::Text)
            .then(|| self.names.text.clone())
            .flatten();
        for (i, n) in names.iter().enumerate() {
            let words = display_name(n);
            let bytes = match &form {
                Some(form) => {
                    let t = crate::text::Template::words(&words);
                    let line = self.pos(e.range).line;
                    self.texts.push((t.key(&form.prefix), t.fluent(), line));
                    crate::text::literal(form, &t)
                }
                None => words.into_bytes(),
            };
            let n = bytes.len() as i32;
            let d = self.data(bytes);
            let is = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I32, v[0].clone(), Operand::I32(i as i32)),
            );
            self.emit_if(
                is,
                vec![
                    Inst::Set(ptr, Expr::Op(Operand::Data(d))),
                    Inst::Set(len, Expr::Op(Operand::I32(n))),
                ],
                vec![],
            );
        }
        vec![Operand::Local(ptr), Operand::Local(len)]
    }

    fn expr_start(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Start {
            unit,
            qualified,
            args,
            params,
            ..
        } = &e.kind
        else {
            unreachable!("`expr_start` lowers its own kind")
        };
        // The start's frame: the arguments, as the function's parameters.
        let mut vals: Vec<(Ty, Vec<Local>)> = Vec::new();
        for (x, ty) in args.iter().zip(params) {
            let v = self.expr(x);
            let v = if ty.is_carrier() && x.ty.is_narrowed() {
                v[v.len().saturating_sub(2)..].to_vec()
            } else {
                v
            };
            let ls: Vec<Local> = flat(*ty).into_iter().map(|t| self.temp(t)).collect();
            for (l, o) in ls.iter().zip(v) {
                self.emit(Inst::Set(*l, Expr::Op(o)));
            }
            vals.push((*ty, ls));
        }
        let mut size = 16i32;
        let mut strings = Vec::new();
        let mut lists = Vec::new();
        for (ty, ls) in &vals {
            let mut j = 0;
            for piece in Self::shape(*ty) {
                match piece {
                    Piece::Handle => j += 1,
                    Piece::Player => {
                        size += 20;
                        j += 5;
                    }
                    Piece::Str => {
                        size += 10;
                        strings.push(ls[j + 1]);
                        j += 2;
                    }
                    Piece::List(item) => {
                        lists.push((item, ls[j], ls[j + 1]));
                        j += 2;
                    }
                    Piece::Map(k, v) => {
                        lists.push((map_row_ty(k, v), ls[j], ls[j + 1]));
                        j += 2;
                    }
                    _ => {
                        size += 10;
                        j += 1;
                    }
                }
            }
        }
        let total = self.temp(ValTy::I32);
        self.emit(Inst::Set(total, Expr::Op(Operand::I32(size))));
        for st in strings {
            self.emit(Inst::Set(
                total,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    Operand::Local(total),
                    Operand::Local(st),
                ),
            ));
        }
        let holds_list = !lists.is_empty();
        for (item, rows, n) in lists {
            let more = self.frame_list_size(item, Operand::Local(rows), Operand::Local(n));
            self.emit(Inst::Set(
                total,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(total), more),
            ));
        }
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::Local(total), Operand::I32(8)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        for (ty, ls) in &vals {
            self.encode(*ty, ls, p);
        }
        let len = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Local(p),
                Operand::Local(buf),
            ),
        );
        if holds_list {
            self.frame_cap(
                len.clone(),
                "what this task is started with takes more than 16 KiB, the most a paused call keeps".into(),
                e.range,
            );
        }
        let id = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(START_TASK.into()),
            args: vec![
                Operand::I32(i32::from(*unit)),
                Operand::Local(SELF_ID),
                Operand::I32(suspend::function_id(qualified) as i32),
                Operand::I32(suspend::start_site_id(qualified) as i32),
                Operand::I64(suspend::start_layout(params, self.names) as i64),
                Operand::Local(buf),
                len,
            ],
            results: vec![id],
        });
        vec![Operand::Local(id)]
    }

    fn expr_wait(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Wait(_) = &e.kind else {
            unreachable!("`expr_wait` lowers its own kind")
        };
        // Only a function that waits has waits; its statements reach them
        // through `stmt_sites`.
        self.emit(Inst::Trap);
        flat(e.ty).into_iter().map(zero_of).collect()
    }

    /// The amount type's name for a `Ty::Amount`: the guest names kinds by it.
    fn conserved_name(&self, ty: Ty) -> String {
        match ty {
            Ty::Conserved(a) => format!("#{a}"),
            _ => String::new(),
        }
    }

    /// A negative count to split or take is a fault [O7].
    fn negative_count(&mut self, n: Operand, at: TextRange) {
        let neg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, n, Operand::I64(0)),
        );
        self.fault_if(
            neg,
            "an amount can't be split by a negative count".into(),
            at,
        );
    }

    /// Whether working out `e` may do something a failed call's nested run must
    /// undo: a call of the mod's, a host member that does more than read, an
    /// amount moved, a map's entry taken out, a task started [A2, open question 2
    /// of rung 12]. A value, a local, a read: nothing.
    fn works(&self, e: &TE) -> bool {
        let does = match &e.kind {
            TK::Call { .. }
            | TK::RemoteCall { .. }
            | TK::TraitCall { .. }
            | TK::Start { .. }
            | TK::Wait(_)
            | TK::Mint { .. } => true,
            TK::HostCall { binding, .. } => {
                self.names.pure_of(*binding).is_none() && !self.names.reads.contains(binding)
            }
            TK::ConservedVar { op, .. } | TK::ConservedHeld { op, .. } => {
                *op != ConservedUse::Value
            }
            TK::MapKey { op, .. } => *op == patina_sema::thir::MapOp::Remove,
            _ => false,
        };
        if does {
            return true;
        }
        let (mut exprs, mut lists) = (Vec::new(), Vec::new());
        patina_sema::thir::children(e, &mut |x| exprs.push(x), &mut |l| lists.push(l));
        exprs.iter().any(|x| self.works(x))
            || lists.iter().any(|l| l.iter().any(|s| self.stmt_works(s)))
    }

    /// Whether a statement inside an argument (a closure's, a value `if`'s) may
    /// do work ([`Self::works`]).
    fn stmt_works(&self, s: &patina_sema::thir::Stmt) -> bool {
        let mut found = false;
        patina_sema::thir::walk(std::slice::from_ref(s), &mut |n| {
            match n {
                patina_sema::thir::Node::Stmt(
                    patina_sema::thir::Stmt::Assign { .. }
                    | patina_sema::thir::Stmt::MapSet { .. }
                    | patina_sema::thir::Stmt::Emit { .. },
                ) => found = true,
                patina_sema::thir::Node::Expr(x) => found = found || self.works(x),
                _ => {}
            }
            !found
        });
        found
    }

    /// Open a nested run before a failing call's arguments are worked out, with
    /// the run's frames saved first when `frames` ([`Self::call_fn_in`] ends it).
    fn open_nested(&mut self, frames: bool) -> Local {
        let saved = self.temp(ValTy::I32);
        if frames {
            self.save_frames(saved);
        }
        self.emit(Inst::RunBegin);
        saved
    }

    /// The run's frames saved into `saved`, for a failed call to put back
    /// ([`crate::SAVE_FRAMES`]). A frame holds where each of its maps' rows are,
    /// and a change to a map is made in its rows when no one else reads them
    /// ([`crate::maps::ROOM`]): so the maps of every unit's vars are marked as read
    /// first ([`crate::SHARE_FRAMES`]), and a change the call makes, to this unit's
    /// map or to one of a unit it needs, is made in new rows, leaving the rows the
    /// saved frame names as they were. A value put in place of a key's, an entry
    /// taken out and one added are all undone with the frame [A2, A5].
    fn save_frames(&mut self, saved: Local) {
        if self.names.map_vars {
            self.emit(Inst::Call {
                callee: Callee::Func(crate::SHARE_FRAMES.into()),
                args: vec![Operand::Local(CTX)],
                results: vec![],
            });
        }
        self.emit(Inst::Call {
            callee: Callee::Func(crate::SAVE_FRAMES.into()),
            args: vec![Operand::Local(CTX)],
            results: vec![saved],
        });
    }

    /// The run's frames put back as they were when `saved` was taken, when the
    /// call whose results are `out` failed.
    fn restore_if_failed(&mut self, out: &[Operand], saved: Local) {
        let failed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, out[0].clone(), Operand::I32(-1)),
        );
        self.emit_if(
            failed,
            vec![Inst::Call {
                callee: Callee::Func(crate::RESTORE_FRAMES.into()),
                args: vec![Operand::Local(CTX), Operand::Local(saved)],
                results: vec![],
            }],
            vec![],
        );
    }

    /// Call a function of the mod: a function that can fail runs in a nested run,
    /// undone with the frames it changed when it fails [A1, A2]. `frames`: the call
    /// shares this run's frame table (a call on the same entity). `opened`: a nested
    /// run already opened (the frames saved before it) when its arguments did work.
    fn call_fn_in(
        &mut self,
        callee: Callee,
        args: Vec<Operand>,
        ret: Ty,
        fails: Option<Ty>,
        frames: bool,
        opened: Option<Local>,
    ) -> Vec<Operand> {
        let results: Vec<Local> = flat_result(ret, fails)
            .into_iter()
            .map(|t| self.temp(t))
            .collect();
        if fails.is_none() {
            self.emit(Inst::Call {
                callee,
                args,
                results: results.clone(),
            });
            return results.into_iter().map(Operand::Local).collect();
        }
        let saved = match opened {
            Some(saved) => saved,
            None => self.open_nested(frames),
        };
        self.emit(Inst::Call {
            callee,
            args,
            results: results.clone(),
        });
        let ok = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(results[0]),
                Operand::I32(-1),
            ),
        );
        self.emit(Inst::RunEnd { ok: ok.clone() });
        if frames {
            self.emit_if(
                ok,
                vec![],
                vec![Inst::Call {
                    callee: Callee::Func(crate::RESTORE_FRAMES.into()),
                    args: vec![Operand::Local(CTX), Operand::Local(saved)],
                    results: vec![],
                }],
            );
        }
        results.into_iter().map(Operand::Local).collect()
    }

    fn binary(&mut self, op: TB, a: &TE, b: &TE, at: TextRange) -> Vec<Operand> {
        if matches!(op, TB::And | TB::Or) {
            return self.binary_logic(op, a, b);
        }
        if matches!(op, TB::Eq | TB::Ne) {
            if let Some(out) = self.binary_none(op, a, b) {
                return out;
            }
            if let Some(out) = self.binary_none(op, b, a) {
                return out;
            }
        }
        // Both operands, left then right. A chain of operators nests one level a
        // term, so this frame keeps only the two values; what is done with them
        // nests no further and has frames of its own (call K).
        let av = self.expr(a);
        let bv = self.expr(b);
        if matches!(op, TB::Eq | TB::Ne) && (is_blockpos(a.ty) || self.is_area(a.ty)) {
            return self.binary_cells(op, a.ty, av, bv);
        }
        if is_blockpos(a.ty) || is_blockpos(b.ty) {
            return self.binary_blocks(op, av, bv);
        }
        // `world.block_at(p) != @base:grass`: none is no type [B6].
        let maybe = |x: Ty, y: Ty| matches!(x, Ty::Opt(inner) if *inner == y);
        if matches!(op, TB::Eq | TB::Ne) && maybe(a.ty, b.ty) {
            return self.binary_maybe(op, b.ty, av, bv, at);
        }
        if matches!(op, TB::Eq | TB::Ne) && maybe(b.ty, a.ty) {
            return self.binary_maybe(op, a.ty, bv, av, at);
        }
        if let (TB::Eq | TB::Ne, Ty::Opt(inner)) = (op, a.ty)
            && a.ty == b.ty
            && !inner.has_niche()
        {
            return self.binary_maybe_both(op, *inner, av, bv, at);
        }
        if is_vec(a.ty) || is_vec(b.ty) {
            self.binary_places(op, av, bv)
        } else {
            self.binary_values(op, a.ty, b.ty, av, bv, at)
        }
    }

    /// `x == none` (`none` written as `none` here) of an `x: T?` whose `T` has no
    /// `==` of its own: whether `x` is there, as `if let` asks it, and `!=` the other
    /// way. The `none` is a constant and isn't worked out. An `Entity?` or an
    /// asset's `T?` (which `==` compared before any other optional could be) keeps
    /// the comparison it had, so mods already built compile to the same bytes.
    fn binary_none(&mut self, op: TB, none: &TE, x: &TE) -> Option<Vec<Operand>> {
        let Ty::Opt(inner) = x.ty else {
            return None;
        };
        let compared = inner.is_carrier() || matches!(*inner, Ty::Host(h) if h.repr == Repr::Asset);
        if !matches!(none.kind, TK::None) || compared {
            return None;
        }
        let v = self.expr(x);
        let there = self.is_some(x.ty, &v);
        Some(if op == TB::Ne {
            vec![there]
        } else {
            vec![self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, there))]
        })
    }

    /// A block's place and an offset, axis by axis [B6]. Coordinates are well
    /// inside an `i64`, so nothing here can pass its ends.
    fn binary_blocks(&mut self, op: TB, av: Vec<Operand>, bv: Vec<Operand>) -> Vec<Operand> {
        let o = if op == TB::Sub {
            BinOp::Sub
        } else {
            BinOp::Add
        };
        (0..3)
            .map(|k| {
                self.set(
                    ValTy::I64,
                    Expr::Bin(o, ValTy::I64, av[k].clone(), bv[k].clone()),
                )
            })
            .collect()
    }

    /// `==` on two block places, axis by axis, or on two areas: the same shape
    /// holding the same cells. A box holds each axis from the smaller of its corners'
    /// to the larger, whichever was written first, so two boxes are the same when
    /// each axis has the same two ends [B6; areas].
    /// Whether `ty` is the host's enum of areas ([`Names::area`]).
    fn is_area(&self, ty: Ty) -> bool {
        self.names.area == Some(ty)
    }

    fn binary_cells(&mut self, op: TB, ty: Ty, av: Vec<Operand>, bv: Vec<Operand>) -> Vec<Operand> {
        let eq = |me: &mut Self, x: &Operand, y: &Operand| {
            me.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I64, x.clone(), y.clone()),
            )
        };
        let and = |me: &mut Self, x: Operand, y: Operand| {
            me.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, x, y))
        };
        let mut same = if self.is_area(ty) {
            // The case, then that shape's values: a box's corners (`from`'s axes,
            // then `to`'s, either way round), a sphere's centre and radius, a
            // column's base, radius and height, each size as the shape takes it.
            let case = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I32, av[0].clone(), bv[0].clone()),
            );
            let mut boxed = Operand::I32(1);
            for k in 0..3 {
                let (af, at, bf, bt) = (&av[1 + k], &av[4 + k], &bv[1 + k], &bv[4 + k]);
                let (ff, tt) = (eq(self, af, bf), eq(self, at, bt));
                let (ft, tf) = (eq(self, af, bt), eq(self, at, bf));
                let kept = and(self, ff, tt);
                let turned = and(self, ft, tf);
                let axis = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, kept, turned));
                boxed = and(self, boxed, axis);
            }
            let (asr, acr, ach) = self.area_sizes(&av);
            let (bsr, bcr, bch) = self.area_sizes(&bv);
            let mut sphere = eq(self, &asr, &bsr);
            let mut column = eq(self, &acr, &bcr);
            let tall = eq(self, &ach, &bch);
            column = and(self, column, tall);
            for k in 0..3 {
                let s = AREA_AT[1] + k;
                let c = AREA_AT[2] + k;
                let ps = eq(self, &av[s], &bv[s]);
                sphere = and(self, sphere, ps);
                let pc = eq(self, &av[c], &bv[c]);
                column = and(self, column, pc);
            }
            let (is_sphere, is_column) = (
                self.area_is(&av, AREA_SPHERE),
                self.area_is(&av, AREA_COLUMN),
            );
            let shaped = self.pick32(is_column, column, boxed);
            let shaped = self.pick32(is_sphere, sphere, shaped);
            and(self, case, shaped)
        } else {
            let mut same = eq(self, &av[0], &bv[0]);
            for k in 1..3 {
                let axis = eq(self, &av[k], &bv[k]);
                same = and(self, same, axis);
            }
            same
        };
        if op == TB::Ne {
            same = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, same));
        }
        vec![same]
    }

    /// Whether two values of `ty` are `==`, as an `i32`: a list's items at each
    /// place ([`Self::same_lists`]), a struct's every field, a `T?` neither there
    /// or both there and the same, and anything else as `==` has it [T3,
    /// dec:1001]. Written in place, as a list's `contains` is: a type nests only
    /// as deep as it is written.
    fn same_values(
        &mut self,
        ty: Ty,
        av: Vec<Operand>,
        bv: Vec<Operand>,
        at: TextRange,
    ) -> Operand {
        match ty {
            Ty::List(item) => self.same_lists(*item, &av, &bv, at),
            Ty::Struct(s) => {
                let mut same = Operand::I32(1);
                for (k, (_, fty)) in s.fields.iter().enumerate() {
                    let (start, n) = field_span(ty, k);
                    let (x, y) = (&av[start..start + n], &bv[start..start + n]);
                    let field = self.same_values(*fty, x.to_vec(), y.to_vec(), at);
                    same = if k == 0 {
                        field
                    } else {
                        self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, same, field))
                    };
                }
                same
            }
            Ty::Opt(inner) if !inner.has_niche() => {
                self.binary_maybe_both(TB::Eq, *inner, av, bv, at)[0].clone()
            }
            _ => self
                .binary_values(TB::Eq, ty, ty, av, bv, at)
                .first()
                .cloned()
                .unwrap_or(Operand::I32(1)),
        }
    }

    /// Whether two lists of `item`s are `==`: as many items, and each the same as
    /// the other's at its place. The first that differs ends it.
    fn same_lists(&mut self, item: Ty, av: &[Operand], bv: &[Operand], at: TextRange) -> Operand {
        let stride = list_stride(item) as i32;
        let same = self.temp(ValTy::I32);
        self.emit(Inst::Set(
            same,
            Expr::Bin(BinOp::Eq, ValTy::I32, av[1].clone(), bv[1].clone()),
        ));
        let (pa, pb, i) = (
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
        );
        self.emit(Inst::Set(pa, Expr::Op(av[0].clone())));
        self.emit(Inst::Set(pb, Expr::Op(bv[0].clone())));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        self.out.push(Vec::new());
        let end = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), av[1].clone()),
        );
        let differs = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(same)),
        );
        let done = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, end, differs));
        self.emit(Inst::BrIf(done, 1));
        let x = self.load_row(item, Operand::Local(pa), 0);
        let y = self.load_row(item, Operand::Local(pb), 0);
        let one = self.same_values(item, x, y, at);
        self.emit(Inst::Set(same, Expr::Op(one)));
        for p in [pa, pb] {
            self.emit(Inst::Set(
                p,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    Operand::Local(p),
                    Operand::I32(stride),
                ),
            ));
        }
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_end();
        Operand::Local(same)
    }

    /// Two `T?` that carry whether they are there first: alike when neither is,
    /// or both are and are equal; `!=` is the other way.
    fn binary_maybe_both(
        &mut self,
        op: TB,
        ty: Ty,
        a: Vec<Operand>,
        b: Vec<Operand>,
        at: TextRange,
    ) -> Vec<Operand> {
        let same_there = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I32, a[0].clone(), b[0].clone()),
        );
        let neither = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, a[0].clone()));
        let eq = self.binary_values(TB::Eq, ty, ty, a[1..].to_vec(), b[1..].to_vec(), at);
        let equal_or_neither = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Or, ValTy::I32, neither, eq[0].clone()),
        );
        let alike = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::And, ValTy::I32, same_there, equal_or_neither),
        );
        if op == TB::Eq {
            vec![alike]
        } else {
            vec![self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, alike))]
        }
    }

    /// `m == v` of an `m: T?` that carries whether it is there first: there, and
    /// equal; `!=` is the other way.
    fn binary_maybe(
        &mut self,
        op: TB,
        ty: Ty,
        maybe: Vec<Operand>,
        v: Vec<Operand>,
        at: TextRange,
    ) -> Vec<Operand> {
        let there = maybe[0].clone();
        let eq = self.binary_values(TB::Eq, ty, ty, maybe[1..].to_vec(), v, at);
        let both = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::And, ValTy::I32, there, eq[0].clone()),
        );
        if op == TB::Eq {
            vec![both]
        } else {
            vec![self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, both))]
        }
    }

    /// `a && b`, `a || b`: the right side only when the left does not decide.
    fn binary_logic(&mut self, op: TB, a: &TE, b: &TE) -> Vec<Operand> {
        let out = self.temp(ValTy::I32);
        let av = self.expr(a);
        self.emit(Inst::Set(out, Expr::Op(av[0].clone())));
        self.out.push(Vec::new());
        let bv = self.expr(b);
        self.emit(Inst::Set(out, Expr::Op(bv[0].clone())));
        let right = self.out.pop().expect("the branch");
        let (then, otherwise) = if op == TB::And {
            (right, vec![])
        } else {
            (vec![], right)
        };
        self.emit_if(Operand::Local(out), then, otherwise);
        vec![Operand::Local(out)]
    }

    /// An operator on places (`Vec3`), coordinate by coordinate; a plain number on
    /// either side goes with each.
    fn binary_places(&mut self, op: TB, av: Vec<Operand>, bv: Vec<Operand>) -> Vec<Operand> {
        let o = match op {
            TB::Add => BinOp::Add,
            TB::Sub => BinOp::Sub,
            TB::Mul => BinOp::Mul,
            _ => BinOp::DivS,
        };
        let pick = |v: &[Operand], k: usize| -> Operand {
            if v.len() == 3 {
                v[k].clone()
            } else {
                v[0].clone()
            }
        };
        (0..3)
            .map(|k| {
                self.set(
                    ValTy::F64,
                    Expr::Bin(o, ValTy::F64, pick(&av, k), pick(&bv, k)),
                )
            })
            .collect()
    }

    /// An operator on two plain values of types `aty` and `bty`.
    fn binary_values(
        &mut self,
        op: TB,
        aty: Ty,
        bty: Ty,
        av: Vec<Operand>,
        bv: Vec<Operand>,
        at: TextRange,
    ) -> Vec<Operand> {
        // Two lists or two structs, and so a list's `contains` of either (a struct
        // of no fields too) [T3, dec:1001].
        if matches!(op, TB::Eq | TB::Ne) && matches!(aty, Ty::List(_) | Ty::Struct(_)) {
            let same = self.same_values(aty, av, bv, at);
            return vec![if op == TB::Ne {
                self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, same))
            } else {
                same
            }];
        }
        if av.is_empty() || bv.is_empty() {
            return vec![];
        }
        // Two block places or two areas, as `==` has them (a list's `contains`
        // too) [B6; areas].
        if matches!(op, TB::Eq | TB::Ne) && (is_blockpos(aty) || self.is_area(aty)) {
            return self.binary_cells(op, aty, av, bv);
        }
        // `min`, `max`: one of the two, whichever the comparison picks; the first
        // of two alike. Of floats a NaN never wins (IEEE maxNum, minNum): the first
        // when the second is NaN, and the comparison of a NaN first fails, so the
        // second; NaN only when both are [the owner's decision, 2026-12-05].
        if matches!(op, TB::Min | TB::Max) {
            let float = aty.is_floating() || bty.is_floating();
            let ty = if float { ValTy::F64 } else { ValTy::I64 };
            let pick = if op == TB::Max {
                BinOp::GeS
            } else {
                BinOp::LeS
            };
            let mut first = self.set(
                ValTy::I32,
                Expr::Bin(pick, ty, av[0].clone(), bv[0].clone()),
            );
            if float {
                let second_nan = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Ne, ty, bv[0].clone(), bv[0].clone()),
                );
                first = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Or, ValTy::I32, first, second_nan),
                );
            }
            let out = self.temp(ty);
            self.emit_if(
                first,
                vec![Inst::Set(out, Expr::Op(av[0].clone()))],
                vec![Inst::Set(out, Expr::Op(bv[0].clone()))],
            );
            return vec![Operand::Local(out)];
        }
        let cmp = match op {
            TB::Lt => Some(BinOp::LtS),
            TB::Le => Some(BinOp::LeS),
            TB::Gt => Some(BinOp::GtS),
            TB::Ge => Some(BinOp::GeS),
            TB::Eq => Some(BinOp::Eq),
            TB::Ne => Some(BinOp::Ne),
            _ => None,
        };
        // A moment and a time, or two moments [A8].
        if (aty == Ty::Moment || bty == Ty::Moment) && cmp.is_none() {
            return self.binary_moment(op, (aty, bty), av, bv);
        }
        // Two players: one player when their lasting ids are the same.
        if aty.is_narrowed() && bty.is_narrowed() {
            let half = |me: &mut Self, k: usize| {
                me.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, av[k].clone(), bv[k].clone()),
                )
            };
            let (hi, lo) = (half(self, 1), half(self, 2));
            let same = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, hi, lo));
            return vec![if op == TB::Ne {
                self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, same))
            } else {
                same
            }];
        }
        // Two entities: the same entity when their lasting ids are (a handle is
        // only this run's name for it) [H6].
        if aty.is_carrier() && bty.is_carrier() {
            let same = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Eq, ValTy::I64, av[1].clone(), bv[1].clone()),
            );
            return vec![if op == TB::Ne {
                self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, same))
            } else {
                same
            }];
        }
        if aty.is_floating() || bty.is_floating() {
            // Floats and quantities: no overflow to check (they go to infinity).
            let o = cmp.unwrap_or(match op {
                TB::Add => BinOp::Add,
                TB::Sub => BinOp::Sub,
                TB::Mul => BinOp::Mul,
                _ => BinOp::DivS,
            });
            let ty = if cmp.is_some() {
                ValTy::I32
            } else {
                ValTy::F64
            };
            return vec![self.set(ty, Expr::Bin(o, ValTy::F64, av[0].clone(), bv[0].clone()))];
        }
        match (op, aty) {
            (TB::Add | TB::Sub | TB::Mul | TB::Div | TB::Rem, _) => {
                vec![self.int_op(op, av[0].clone(), bv[0].clone(), at)]
            }
            // In a brush's code a block is its value and its type: two blocks are
            // the same when their types are, so grass in any state is grass [B6;
            // rung 16]. A value the editor gave no type is the same only as itself.
            (TB::Eq | TB::Ne, t) if self.layout.tool && Some(t) == self.names.tool_value => {
                vec![self.tool_value_eq(op == TB::Eq, &av, &bv)]
            }
            // A blueprint in a brush's code is its number in the stroke [rung 16].
            (TB::Eq | TB::Ne, t) if self.layout.tool && Some(t) == self.names.tool_index => {
                let o = if op == TB::Eq { BinOp::Eq } else { BinOp::Ne };
                vec![self.set(
                    ValTy::I32,
                    Expr::Bin(o, ValTy::I32, av[0].clone(), bv[0].clone()),
                )]
            }
            // Text, and an asset by its key (`@base:grass`) [B6].
            (_, t)
                if matches!(t, Ty::Str | Ty::Text)
                    || matches!(t, Ty::Host(h) if h.repr == Repr::Asset) =>
            {
                let r = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::runtime::STR_EQ.into()),
                    args: vec![av[0].clone(), av[1].clone(), bv[0].clone(), bv[1].clone()],
                    results: vec![r],
                });
                if op == TB::Ne {
                    vec![self.set(
                        ValTy::I32,
                        Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(r)),
                    )]
                } else {
                    vec![Operand::Local(r)]
                }
            }
            // An enum whose cases carry values, compared with one of its cases that
            // carries none (the checker takes no other): the same when the value is
            // that case, its first flat value [A3].
            (_, Ty::Bool | Ty::Enum(_) | Ty::Payload(_)) => vec![self.set(
                ValTy::I32,
                Expr::Bin(
                    cmp.expect("a comparison"),
                    ValTy::I32,
                    av[0].clone(),
                    bv[0].clone(),
                ),
            )],
            _ => vec![self.set(
                ValTy::I32,
                Expr::Bin(
                    cmp.expect("a comparison"),
                    ValTy::I64,
                    av[0].clone(),
                    bv[0].clone(),
                ),
            )],
        }
    }
}

impl Lw<'_> {
    /// A moment a time later or earlier, or the time between two moments [A8]. A
    /// moment is milliseconds; a time is rounded to the nearest one (a half up),
    /// and a moment past the ints' end fails the run as any int would.
    fn binary_moment(
        &mut self,
        op: TB,
        (aty, bty): (Ty, Ty),
        av: Vec<Operand>,
        bv: Vec<Operand>,
    ) -> Vec<Operand> {
        let ms = |me: &mut Self, secs: Operand| -> Operand {
            let scaled = me.set(
                ValTy::F64,
                Expr::Bin(
                    BinOp::Mul,
                    ValTy::F64,
                    secs,
                    Operand::F64(1000f64.to_bits()),
                ),
            );
            let plus = me.set(
                ValTy::F64,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::F64,
                    scaled,
                    Operand::F64(0.5f64.to_bits()),
                ),
            );
            let down = me.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, plus));
            me.set(ValTy::I64, Expr::Un(UnOp::F64ToI64, ValTy::F64, down))
        };
        match (aty, op) {
            // Moment minus moment: the time between, in seconds.
            (Ty::Moment, TB::Sub) if bty == Ty::Moment => {
                let d = self.saturating(TB::Sub, av[0].clone(), bv[0].clone());
                let f = self.set(ValTy::F64, Expr::Un(UnOp::I64ToF64, ValTy::I64, d));
                vec![self.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::DivS, ValTy::F64, f, Operand::F64(1000f64.to_bits())),
                )]
            }
            // Moment plus or minus a time.
            (Ty::Moment, _) => {
                let d = ms(self, bv[0].clone());
                vec![self.saturating(op, av[0].clone(), d)]
            }
            // A time plus a moment.
            _ => {
                let d = ms(self, av[0].clone());
                vec![self.saturating(op, d, bv[0].clone())]
            }
        }
    }

    /// `a + b` or `a - b` on `i64`s, held at the largest or the smallest value
    /// where it would pass them: a moment saturates, it does not fail [A8].
    fn saturating(&mut self, op: TB, a: Operand, b: Operand) -> Operand {
        let (bop, sub) = match op {
            TB::Sub => (BinOp::Sub, true),
            _ => (BinOp::Add, false),
        };
        let r = self.temp(ValTy::I64);
        self.emit(Inst::Set(
            r,
            Expr::Bin(bop, ValTy::I64, a.clone(), b.clone()),
        ));
        // It passed them when the result's sign is not what the operands say:
        // for a sum, both differ from it; for a difference, `a` differs from `b`
        // and from the result.
        let ar = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Xor, ValTy::I64, a.clone(), Operand::Local(r)),
        );
        let other = if sub {
            self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, b.clone()))
        } else {
            self.set(
                ValTy::I64,
                Expr::Bin(BinOp::Xor, ValTy::I64, b.clone(), Operand::Local(r)),
            )
        };
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ar, other));
        let passed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        );
        // Upwards when `b` pushed it up: a sum with `b` above 0, a difference with
        // `b` below.
        let up = self.set(
            ValTy::I32,
            Expr::Bin(
                if sub { BinOp::LtS } else { BinOp::GtS },
                ValTy::I64,
                b,
                Operand::I64(0),
            ),
        );
        self.emit_if(
            passed,
            vec![Inst::If {
                cond: up,
                then: vec![Inst::Set(r, Expr::Op(Operand::I64(i64::MAX)))],
                otherwise: vec![Inst::Set(r, Expr::Op(Operand::I64(i64::MIN)))],
            }],
            vec![],
        );
        Operand::Local(r)
    }
}

/// The most bytes [`Lw::postcard_out`] writes for a value of type `ty`: the
/// checker's own measure, which refuses a struct past the size its host trait
/// takes (P0851).
fn postcard_size(ty: Ty) -> u32 {
    ty.postcard_size()
}

/// Whether [`Lw::postcard_out`] writes a value of type `ty` as data has it: one whose
/// bytes have a most, and whose slots are its bytes. Text, a list, a map, an entity, a
/// task, and a time, which data has as its text, are written by the backend's encoder
/// ([`crate::DATA_ENCODE`]).
fn written_inline(ty: Ty) -> bool {
    match ty {
        Ty::Time => false,
        Ty::Int | Ty::Bool | Ty::Enum(_) => true,
        Ty::Host(h) if h.repr.layout().is_some_and(|l| l.plain) => true,
        Ty::Opt(t) => written_inline(*t),
        Ty::Struct(s) => s.fields.iter().all(|(_, t)| written_inline(*t)),
        Ty::Payload(p) => {
            (p.cases.iter()).all(|(_, fs)| fs.iter().all(|(_, t)| written_inline(*t)))
        }
        t => t.is_floating(),
    }
}

/// A place (`Vec3`): three floats.
fn is_vec(ty: Ty) -> bool {
    ty.is_float_vector()
}

fn is_blockpos(ty: Ty) -> bool {
    ty.is_whole_vector()
}

/// A case name as players read it: `red` is `Red`, `in_out` is `In out`.
pub fn display_name(case: &str) -> String {
    let words = case.replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// `start(unit, owner, function, site, layout, locals, len) -> task`: the
/// host backend's entry that starts a task (`start f()`).
pub const START_TASK: &str = "patina.task.start";

/// The task runtime the host backend provides (module docs of [`crate::suspend`]).
pub mod task_rt {
    /// `() -> (site, locals_ptr)`: the frame being resumed, and move to the next.
    pub const NEXT_FRAME: &str = "patina.task.next_frame";
    /// `(function, site, layout, ptr, len)`: push this call's frame (innermost first).
    /// A push past [`MAX_FRAMES`] fails the run: calls that wait nest 32 deep at most.
    pub const PUSH_FRAME: &str = "patina.task.push_frame";
    /// The most frames a paused call's stack holds: the call that would make one
    /// more fails the run at that call.
    pub const MAX_FRAMES: i32 = 32;
    /// `() -> i32`: the task is being cancelled.
    pub const CANCELLING: &str = "patina.task.cancelling";
    pub const SET_CANCELLING: &str = "patina.task.set_cancelling";
    /// `() -> i64`: the world's tick.
    pub const NOW: &str = "patina.task.now";
    /// `(seconds f64) -> i64`: a time in ticks.
    pub const TICKS: &str = "patina.task.ticks";
    /// `() -> (at i64, every i32)` and `(at, every)`: the wake being built.
    pub const WAKE_GET: &str = "patina.task.wake_get";
    pub const WAKE_SET: &str = "patina.task.wake_set";
    /// `(lasting id i64, part i64)`: the wake being built also comes when that
    /// part of that entity changes [I5]. A wake set afterwards drops the watches;
    /// [`WAKE_GET`] counts a wake that watches as one that comes every tick, so a
    /// race that rebuilds its wake over a call's polls it as before.
    pub const WATCH: &str = "patina.task.watch";
    /// `()`: push the frames below this call again, as they were.
    pub const KEEP_INNER: &str = "patina.task.keep_inner";
    /// `(lasting id i64, key i64)`: the pause also waits for the event of that key
    /// about that entity (`tasks.pause-on`) [I4c]. The events listed are dropped
    /// when a task's resume begins and when a race resolves, never by a wake set:
    /// a racing call's events stay in the race's pause. [`WAKE_GET`] counts a wake
    /// with events as one that comes every tick, so a race resumes such a call each
    /// pass and it lists them again.
    pub const ON_EVENT: &str = "patina.task.on_event";
    /// `(lasting id i64)`: the pause also ends when that entity is gone [I4c].
    pub const GONE_ON: &str = "patina.task.gone_on";
    /// `(key i64, lasting id i64) -> (taken i32, ptr i32, len i32)`: whether this
    /// resume came of the event of that key (about that entity, unless the id is
    /// 0), taken so nothing else reads it; and the event's record, as its decoder
    /// ([`EVENT_TAKE`]) reads it [I4c].
    pub const TAKE_EVENT: &str = "patina.task.take_event";
    /// `()`: drop the events and the entities listed so far: a race resolved [I4c].
    pub const EVENTS_CLEAR: &str = "patina.task.events_clear";
    /// `(key i64)`: the pause also waits for the signal of that key: a dependency's
    /// function that waits answers on it [crossmod-1 W].
    pub const ON_SIGNAL: &str = "patina.task.on_signal";
    /// `(key i64) -> (taken i32, ptr i32, len i32)`: whether this resume came of the
    /// signal of that key, taken so nothing else reads it, and its payload
    /// [crossmod-1 W].
    pub const TAKE_SIGNAL: &str = "patina.task.take_signal";
    /// `<EVENT_TAKE><decoder>(ptr i32, len i32) -> (is it i32, values…)`: an
    /// event's record read: whether it is the event (a case of a host event), and
    /// its values' flat values [I4c]. The host backend provides one for each
    /// event a mod waits for.
    pub const EVENT_TAKE: &str = "patina.event.take.";
    /// `() -> i32`: how many frames this resume has pushed so far [O4: a race of
    /// several calls counts each call's].
    pub const PUSHED: &str = "patina.task.pushed";
    /// `(n)`: push the next `n` frames to resume again, as they were, and move past
    /// them: a racing call that is not due keeps its frames [O4].
    pub const KEEP_NEXT: &str = "patina.task.keep_next";
    /// `(n)`: the last `n` frames pushed are the next to resume, before the rest: a
    /// racing call that paused this resume, then lost, is resumed to be cancelled
    /// [O4].
    pub const REWIND: &str = "patina.task.rewind";
    /// `(lasting id i64) -> handle i64`: the entity a paused call kept, found again
    /// for this run. No id (0) is no entity (0); one that is gone is [`GONE`].
    pub const AGAIN: &str = "patina.task.again";
    /// `(id high i64, id low i64) -> (peer i64, body handle i64, body id i64)`: the
    /// narrowed handle (a player, on Manifold) a paused call kept, as it is now: where
    /// it is connected, and its body. One that has left has no peer (0) and the body
    /// [`GONE`].
    pub const NARROWED_AGAIN: &str = "patina.task.narrowed_again";
    /// `(stored handle i64, lasting id i64) -> handle i64`: the entity a var holds,
    /// as its unit's state is read from the engine. Its handle in this run;
    /// 0 when it was spawned in this tick and is not in the world yet; [`GONE`]
    /// when it is gone, which the var then reads as `none`. On a player's machine,
    /// which cannot look an entity up, the handle it was sent.
    pub const VAR_FOUND: &str = "patina.var.entity.found";
    /// `(handle i64) -> stored i64`: what is written for an entity a var holds. Its
    /// handle; for one spawned in this run (no handle yet), a mark of the tick,
    /// which [`VAR_FOUND`] knows it by until the tick is over.
    pub const VAR_KEPT: &str = "patina.var.entity.kept";
    /// The handle of an entity that was kept and is gone: never one of the
    /// engine's, so whatever is asked of it is refused as gone. (0 is an entity
    /// spawned in this run, which exists from the next tick.)
    pub const GONE: i64 = -1;
}

impl Lw<'_> {
    fn running(&mut self) -> Operand {
        let rs = self.res.as_ref().expect("resumable").rs;
        self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(rs)),
        )
    }

    /// `rs` is in `a..b`.
    fn resuming_in(&mut self, a: u32, b: u32) -> Operand {
        let rs = self.res.as_ref().expect("resumable").rs;
        let lo = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::GeS,
                ValTy::I32,
                Operand::Local(rs),
                Operand::I32(a as i32),
            ),
        );
        let hi = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::LtS,
                ValTy::I32,
                Operand::Local(rs),
                Operand::I32(b as i32),
            ),
        );
        self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, lo, hi))
    }

    /// The sites that stand in `range`, as numbers `a..b` (empty when none do).
    fn sites_in(&self, range: TextRange) -> (u32, u32) {
        self.res
            .as_ref()
            .map_or((0, 0), |r| r.analysis.sites_in(range))
    }

    /// The sites in a block's statements and its value, as numbers `a..b`.
    fn sites_in_block(&self, stmts: &[Stmt], value: Option<&TE>) -> (u32, u32) {
        let mut out = (0, 0);
        let ranges = stmts.iter().map(Stmt::range).chain(value.map(|v| v.range));
        for r in ranges {
            let (a, b) = self.sites_in(r);
            if a == b {
                continue;
            }
            out = if out.0 == out.1 {
                (a, b)
            } else {
                (out.0.min(a), out.1.max(b))
            };
        }
        out
    }

    /// The number of the site expression `e` is.
    fn site_at(&self, e: &TE) -> u32 {
        self.res
            .as_ref()
            .and_then(|r| r.analysis.site_at(e.range))
            .expect("a site lowering meets is one the analysis numbered")
    }

    /// Put values into a local's slots.
    fn bind(&mut self, local: LocalId, vals: Vec<Operand>) {
        self.disown(local);
        let ls = self.slots[local.0 as usize].clone();
        for (l, v) in ls.into_iter().zip(vals) {
            self.emit(Inst::Set(l, Expr::Op(v)));
        }
    }

    /// Whether an optional value isn't `none`.
    fn is_some(&mut self, ty: Ty, v: &[Operand]) -> Operand {
        if let Ty::Opt(t) = ty
            && !t.has_niche()
        {
            return v.first().cloned().unwrap_or(Operand::I32(0));
        }
        let none = none_of(ty);
        match (v.first(), none.first()) {
            (Some(x), Some(Operand::I64(n))) => self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Ne, ValTy::I64, x.clone(), Operand::I64(*n)),
            ),
            (Some(x), Some(Operand::I32(n))) => self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Ne, ValTy::I32, x.clone(), Operand::I32(*n)),
            ),
            _ => Operand::I32(1),
        }
    }

    /// Before a `for` loop's first pass: every item is worked out once, in order
    /// (call A). A literal has no slot; it is read where it is used.
    fn for_items_first(&mut self, key: u32, items: &[TE]) {
        for (k, item) in items.iter().enumerate() {
            let Some((_, slots)) = self.for_items.get(&(key, k as u32)).cloned() else {
                continue;
            };
            let v = self.expr(item);
            for (l, x) in slots.into_iter().zip(v) {
                self.emit(Inst::Set(l, Expr::Op(x)));
            }
        }
    }

    /// The `for` loop's variable takes item `i`.
    fn for_item(&mut self, key: u32, local: LocalId, items: &[TE], i: Local) {
        for (k, item) in items.iter().enumerate() {
            let is = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I64,
                    Operand::Local(i),
                    Operand::I64(k as i64),
                ),
            );
            self.out.push(Vec::new());
            let v = match self.for_items.get(&(key, k as u32)) {
                Some((_, slots)) => slots.iter().map(|l| Operand::Local(*l)).collect(),
                None => self.expr(item),
            };
            self.bind(local, v);
            let then = self.out.pop().expect("the item");
            self.emit_if(is, then, vec![]);
        }
    }

    fn open_block(&mut self) {
        self.defer_blocks.push(Vec::new());
    }

    /// The block ends: its reached `defer`s run, last first [H5].
    fn close_block(&mut self) {
        let defers = self.defer_blocks.pop().unwrap_or_default();
        for d in defers.into_iter().rev() {
            self.run_defer(d);
        }
    }

    fn run_defer(&mut self, d: u32) {
        let flag = self.defer_flags[&d];
        let body: &[Stmt] = self.defer_bodies[&d];
        self.out.push(Vec::new());
        self.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        self.plain += 1;
        // The body is a block of its own: a `defer` in it runs when it ends, and
        // nothing in it reaches the blocks around.
        let saved = std::mem::take(&mut self.defer_blocks);
        self.open_block();
        for s in body {
            self.stmt_plain(s);
        }
        self.close_block();
        self.defer_blocks = saved;
        self.plain -= 1;
        let then = self.out.pop().expect("the defer");
        self.emit_if(Operand::Local(flag), then, vec![]);
    }

    /// Every reached `defer` of every open block, innermost first: the body is
    /// leaving early (a cancel at a wait).
    fn run_all_defers(&mut self) {
        self.run_defers(0, self.defer_blocks.len());
    }

    /// The reached `defer`s of open blocks `from..to` (outermost is 0), innermost
    /// first.
    fn run_defers(&mut self, from: usize, to: usize) {
        let deferred = self.defer_blocks[from..to].to_vec();
        for b in deferred.iter().rev() {
            for d in b.iter().rev() {
                self.run_defer(*d);
            }
        }
    }

    /// Leaving the body with `vals`: they are copied out first (the defers run
    /// after they are computed), then every open block's reached `defer`s run,
    /// innermost first, each `server { }` block ending after the defers of the
    /// blocks inside it and before those of the blocks around it, which are
    /// predicted code's own and run as such [H5, P2]. The values, copied.
    fn unwind(&mut self, mut vals: Vec<Operand>) -> Vec<Operand> {
        let mut kept = Vec::new();
        for v in vals.drain(..) {
            match v {
                Operand::Local(l) => {
                    let t = self.f.ty_of(l);
                    let c = self.temp(t);
                    self.emit(Inst::Set(c, Expr::Op(Operand::Local(l))));
                    kept.push(Operand::Local(c));
                }
                other => kept.push(other),
            }
        }
        let mut upto = self.defer_blocks.len();
        for (mark, end) in self.context_ends.clone().into_iter().rev() {
            let mark = mark.min(upto);
            self.run_defers(mark, upto);
            self.emit(Inst::Call {
                callee: Callee::Func(end),
                args: vec![],
                results: vec![],
            });
            upto = mark;
        }
        self.run_defers(0, upto);
        kept
    }

    /// Whether an open block has reached a `defer` a way out must run.
    fn has_defers(&self) -> bool {
        self.defer_blocks.iter().any(|b| !b.is_empty())
    }

    /// `return vals`: the `defer`s run first; a resumable function says it returned.
    fn ret(&mut self, vals: Vec<Operand>) {
        let mut kept = self.unwind(vals);
        if self.fails.is_some() {
            kept.insert(0, Operand::I32(-1));
            // A success carries no failure's values [A3].
            kept.extend(fail_flat(self.fails).into_iter().map(zero_of));
        }
        if self.res.is_some() {
            kept.insert(0, Operand::I32(0));
        }
        self.emit(Inst::Return(kept));
    }

    /// Leave with status `status` (1: paused, 2: cancelled) and no values.
    fn leave(&mut self, status: i32) {
        let mut vals = vec![Operand::I32(status)];
        vals.extend(flat(self.ret).into_iter().map(zero_of));
        self.emit(Inst::Return(vals));
    }

    fn begin_resumable(&mut self, analysis: Analysis, mode: Local, fid: u32) {
        let rs = self.temp(ValTy::I32);
        self.emit(Inst::Set(rs, Expr::Op(Operand::I32(0))));
        let mut hidden = BTreeMap::new();
        for (key, place) in &self.for_slots {
            hidden.insert(Hidden::ForIndex(*key), *place);
        }
        for (key, flag) in &self.defer_flags {
            hidden.insert(Hidden::Defer(*key), *flag);
        }
        for s in &analysis.sites {
            for l in &s.live {
                if let Live::Hidden(h) = l
                    && !hidden.contains_key(h)
                    && !matches!(h, Hidden::ForItem(..))
                {
                    let t = match h {
                        Hidden::RaceEvery(_) | Hidden::RaceCallEvery(..) => ValTy::I32,
                        _ => ValTy::I64,
                    };
                    let x = self.temp(t);
                    hidden.insert(*h, x);
                }
            }
        }
        self.res = Some(Res {
            analysis,
            rs,
            fid,
            hidden,
        });
        // Resuming: read this call's frame, put its values back, and go to its site.
        self.out.push(Vec::new());
        let r = self.temp(ValTy::I32);
        let ptr = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::NEXT_FRAME.into()),
            args: vec![],
            results: vec![r, ptr],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(ptr))));
        // Whether the frame is one of this function's: its start, or a site.
        let known = self.temp(ValTy::I32);
        self.emit(Inst::Set(known, Expr::Op(Operand::I32(0))));
        // The start: the arguments.
        let start = suspend::start_site_id(&self.body.qualified);
        let is = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(r),
                Operand::I32(start as i32),
            ),
        );
        self.out.push(Vec::new());
        self.emit(Inst::Set(known, Expr::Op(Operand::I32(1))));
        {
            // A task cancelled before its first lines run never runs them (call
            // E): it has reached no `defer`, so there is nothing to unwind.
            let c = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::CANCELLING.into()),
                args: vec![],
                results: vec![c],
            });
            self.out.push(Vec::new());
            self.leave(2);
            let then = self.out.pop().expect("the cancel");
            self.emit_if(Operand::Local(c), then, vec![]);
        }
        let params: Vec<(Ty, Vec<Local>)> = self
            .body
            .params
            .iter()
            .map(|id| (self.body.local(*id).ty, self.slots[id.0 as usize].clone()))
            .collect();
        for (ty, ls) in &params {
            self.decode(*ty, ls, p);
        }
        let then = self.out.pop().expect("the start");
        self.emit_if(is, then, vec![]);
        let sites = self
            .res
            .as_ref()
            .map(|r| r.analysis.sites.clone())
            .unwrap_or_default();
        for (k, site) in sites.iter().enumerate() {
            let is = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(r),
                    Operand::I32(site.id as i32),
                ),
            );
            self.out.push(Vec::new());
            self.emit(Inst::Set(known, Expr::Op(Operand::I32(1))));
            for l in &site.live {
                let (ty, ls) = self.live_slots(*l);
                self.decode(ty, &ls, p);
            }
            self.emit(Inst::Set(rs, Expr::Op(Operand::I32(k as i32 + 1))));
            let then = self.out.pop().expect("the site");
            self.emit_if(is, then, vec![]);
        }
        // A frame that is none of them: the engine handed over a place this code
        // never declared. The run fails; it never runs from the first line (call
        // C).
        let unknown = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(known)),
        );
        self.fault_if(
            unknown,
            format!(
                "a paused call of `{}` was resumed at a wait this code does not have",
                self.body.qualified
            ),
            self.body.header,
        );
        let resume = self.out.pop().expect("the resume");
        let m = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, Operand::Local(mode), Operand::I32(0)),
        );
        self.emit_if(m, resume, vec![]);
    }

    /// A live value's type and slots.
    fn live_slots(&self, l: Live) -> (Ty, Vec<Local>) {
        match l {
            Live::Local(id) => (self.body.local(id).ty, self.slots[id.0 as usize].clone()),
            Live::Hidden(Hidden::ForItem(key, k)) => self
                .for_items
                .get(&(key, k))
                .cloned()
                .unwrap_or((Ty::Unit, Vec::new())),
            Live::Hidden(h) => {
                let slot = self.res.as_ref().and_then(|r| r.hidden.get(&h).copied());
                let ty = match h {
                    Hidden::Defer(_) | Hidden::RaceEvery(_) | Hidden::RaceCallEvery(..) => Ty::Bool,
                    _ => Ty::Int,
                };
                (ty, slot.into_iter().collect())
            }
        }
    }

    // ---- the frame codec: postcard, as state is [M4] ----

    /// Write flat values `vals` (from `*k`) of a value of type `ty` at `p` as
    /// postcard, advancing `p`: what the host and the value's own decoder in the
    /// guest read (`patina_link::codec`'s cell codec, `decode_cells`, which this
    /// mirrors kind for kind). Plain values, places, structs of them, a `T?` as
    /// whether it is there and then its value, an enum with values as its case and
    /// that case's values. The checker keeps anything else out of a value handed
    /// over as bytes (P0427); if one arrives all the same, the run fails at `at`
    /// rather than hand over bytes whose reader would be one field off.
    fn postcard_out(&mut self, ty: Ty, vals: &[Operand], k: &mut usize, p: Local, at: TextRange) {
        let float = |s: &mut Self, v: Operand| {
            s.emit(Inst::Store {
                ty: MemTy::F64,
                addr: Operand::Local(p),
                offset: 0,
                value: v,
            });
            s.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
            ));
        };
        let byte = |s: &mut Self, v: Operand| {
            s.emit(Inst::Store {
                ty: MemTy::U8,
                addr: Operand::Local(p),
                offset: 0,
                value: v,
            });
            s.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(1)),
            ));
        };
        // A case or an enum's number: a plain varint.
        let number = |s: &mut Self, v: Operand| {
            let v64 = s.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, v));
            let next = s.temp(ValTy::I32);
            s.emit(Inst::Call {
                callee: Callee::Func(VARINT_WRITE.into()),
                args: vec![Operand::Local(p), v64],
                results: vec![next],
            });
            s.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
        };
        match ty {
            Ty::Struct(s) => {
                for (_, t) in &s.fields {
                    self.postcard_out(*t, vals, k, p, at);
                }
            }
            Ty::Host(h) if h.repr.layout().is_some_and(|l| l.plain) => {
                for _ in 0..3 {
                    float(self, vals[*k].clone());
                    *k += 1;
                }
            }
            Ty::Int => {
                self.varint_out(p, vals[*k].clone(), false);
                *k += 1;
            }
            Ty::Bool => {
                byte(self, vals[*k].clone());
                *k += 1;
            }
            Ty::Enum(_) => {
                number(self, vals[*k].clone());
                *k += 1;
            }
            t if t.is_floating() => {
                float(self, vals[*k].clone());
                *k += 1;
            }
            Ty::Opt(t) => {
                let start = if t.has_niche() { *k } else { *k + 1 };
                let there = if t.has_niche() {
                    // There unless it holds the value its type never takes.
                    self.is_some(ty, &vals[*k..])
                } else {
                    vals[*k].clone()
                };
                byte(self, there.clone());
                let mut inner = start;
                self.out.push(Vec::new());
                self.postcard_out(*t, vals, &mut inner, p, at);
                let then = self.out.pop().expect("the value");
                self.emit_if(there, then, vec![]);
                *k = start + flat(*t).len();
            }
            Ty::Payload(pl) => {
                let case = vals[*k].clone();
                *k += 1;
                number(self, case.clone());
                for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                    let start = *k;
                    let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
                    if width > 0 {
                        let is = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::Eq, ValTy::I32, case.clone(), Operand::I32(ci as i32)),
                        );
                        let mut inner = start;
                        self.out.push(Vec::new());
                        for (_, t) in fields {
                            self.postcard_out(*t, vals, &mut inner, p, at);
                        }
                        let then = self.out.pop().expect("the case");
                        self.emit_if(is, then, vec![]);
                    }
                    *k = start + width;
                }
            }
            other => {
                let n = flat(other).len();
                if n > 0 {
                    self.fault_if(
                        Operand::I32(1),
                        "this value holds something the host can't take as plain values".into(),
                        at,
                    );
                }
                *k += n;
            }
        }
    }

    fn varint_out(&mut self, p: Local, v: Operand, signed32: bool) {
        let v64 = if signed32 {
            self.set(ValTy::I64, Expr::Un(UnOp::ExtendS, ValTy::I32, v))
        } else {
            v
        };
        // zigzag: (v << 1) ^ (v >> 63)
        let a = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Shl, ValTy::I64, v64.clone(), Operand::I64(1)),
        );
        let b = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::ShrS, ValTy::I64, v64, Operand::I64(63)),
        );
        let z = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, b));
        let next = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(VARINT_WRITE.into()),
            args: vec![Operand::Local(p), z],
            results: vec![next],
        });
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
    }

    /// A plain (not zigzag) varint at `p`, advancing `p`: a length.
    fn varint_in_plain(&mut self, p: Local) -> Operand {
        let (v, next) = (self.temp(ValTy::I64), self.temp(ValTy::I32));
        self.emit(Inst::Call {
            callee: Callee::Func(VARINT_READ.into()),
            args: vec![Operand::Local(p)],
            results: vec![v, next],
        });
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
        Operand::Local(v)
    }

    fn varint_in(&mut self, p: Local) -> Operand {
        let (v, next) = (self.temp(ValTy::I64), self.temp(ValTy::I32));
        self.emit(Inst::Call {
            callee: Callee::Func(VARINT_READ.into()),
            args: vec![Operand::Local(p)],
            results: vec![v, next],
        });
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
        // unzigzag: (u >> 1) ^ -(u & 1)
        let a = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::ShrU, ValTy::I64, Operand::Local(v), Operand::I64(1)),
        );
        let b = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::And, ValTy::I64, Operand::Local(v), Operand::I64(1)),
        );
        let nb = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), b),
        );
        self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, nb))
    }

    /// How a type's flat values cross a frame: varints, floats, strings.
    fn shape(ty: Ty) -> Vec<Piece> {
        match ty {
            Ty::Int | Ty::Task | Ty::Moment => vec![Piece::Long],
            Ty::Opt(t) if t.has_niche() => Self::shape(*t),
            Ty::Opt(t) => {
                let mut v = vec![Piece::Int];
                v.extend(Self::shape(*t));
                v
            }
            Ty::Bool | Ty::Enum(_) | Ty::Conserved(_) | Ty::Keyed(_) => vec![Piece::Int],
            Ty::Float
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Squared(_) => {
                vec![Piece::Float]
            }
            Ty::Struct(s) => s.fields.iter().flat_map(|(_, t)| Self::shape(*t)).collect(),
            Ty::Payload(p) => {
                let mut v = vec![Piece::Int];
                for (_, fields) in &p.cases {
                    for (_, t) in fields {
                        v.extend(Self::shape(*t));
                    }
                }
                v
            }
            Ty::Str | Ty::Text => vec![Piece::Str],
            // An entity is kept by its lasting id alone, and found again when the
            // call goes on: its handle is only good inside one run [T6].
            Ty::Remote(_) => vec![Piece::Handle, Piece::Long],
            t if t.is_carrier() => vec![Piece::Handle, Piece::Long],
            // A thing: its entity, and which of its units offers the trait.
            // A wide thing is kept as it is: its lasting form finds it again.
            Ty::Thing(_) if wide_things() => vec![Piece::Long; 6],
            Ty::Thing(_) => vec![Piece::Handle, Piece::Long, Piece::Long],
            // A found block is kept as it is: its cell is lasting.
            Ty::FoundHandle => vec![Piece::Long; 5],
            // A player is kept by who they are: where they are connected and
            // their body are asked for again when the call goes on.
            t if t.is_narrowed() => vec![Piece::Player],
            Ty::Host(h) => match h.repr {
                Repr::Clock(_) => vec![Piece::Long],
                Repr::Carrier(_) | Repr::Narrowed(_) => unreachable!("handled above"),
                Repr::Asset => vec![Piece::Str],
                Repr::Entity => vec![Piece::Handle, Piece::Long],
                Repr::EntityName => vec![Piece::Handle, Piece::Long, Piece::Str],
                Repr::Placed => vec![Piece::Long],
                Repr::Unit => vec![],
                // A layout the host keeps its own way: an entity's handle in it
                // is found again by the lasting id after it.
                Repr::Flat(l) if l.kept.is_some() => l
                    .kept
                    .iter()
                    .flatten()
                    .map(|k| match k {
                        Kept::F64 => Piece::Float,
                        Kept::I64 => Piece::Long,
                        Kept::I32 => Piece::Int,
                        Kept::Handle => Piece::Handle,
                        Kept::Str => Piece::Str,
                    })
                    .collect(),
                // A held value lasts one run: the checker keeps a stack from a wait.
                Repr::Flat(l) if l.unique => vec![],
                Repr::Flat(l) => l
                    .slots
                    .iter()
                    .map(|s| match s {
                        LayoutSlot::F64 => Piece::Float,
                        LayoutSlot::I64 => Piece::Long,
                        LayoutSlot::I32 => Piece::Int,
                    })
                    .collect(),
                Repr::Handle => vec![Piece::Long],
            },
            // A range: its first, last and step; or its ends and whether the high
            // one is in [T4].
            Ty::Range(of) if *of == Ty::Int => vec![Piece::Long; 3],
            Ty::Range(_) => vec![Piece::Float, Piece::Float, Piece::Int],
            // A list: its count, then each item as its own value crosses
            // [lang-core-2].
            Ty::List(item) => vec![Piece::List(*item)],
            // A map: its rows as a list of `{ key, value }` records, which is what
            // they are side by side [A5; lang-core-2].
            Ty::Map(kv) => vec![Piece::Map(kv.0, kv.1)],
            _ => vec![],
        }
    }

    /// The most bytes a frame takes for `n` items of type `item` at `rows`: ten for
    /// the count, then each item's pieces (a string's bytes, a list's items) [lang-core-2].
    fn frame_list_size(&mut self, item: Ty, rows: Operand, n: Operand) -> Operand {
        let mut fixed = 0i32;
        let mut texts = Vec::new();
        let mut inner = Vec::new();
        let mut j = 0usize;
        for piece in Self::shape(item) {
            match piece {
                Piece::Handle => j += 1,
                Piece::Player => {
                    fixed += 20;
                    j += 5;
                }
                Piece::Long | Piece::Int => {
                    fixed += 10;
                    j += 1;
                }
                Piece::Float => {
                    fixed += 8;
                    j += 1;
                }
                Piece::Str => {
                    fixed += 10;
                    texts.push(j + 1);
                    j += 2;
                }
                Piece::List(of) => {
                    fixed += 10;
                    inner.push((of, j));
                    j += 2;
                }
                Piece::Map(k, v) => {
                    fixed += 10;
                    inner.push((map_row_ty(k, v), j));
                    j += 2;
                }
            }
        }
        let per = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Mul, ValTy::I32, n.clone(), Operand::I32(fixed)),
        );
        let total = self.temp(ValTy::I32);
        self.emit(Inst::Set(
            total,
            Expr::Bin(BinOp::Add, ValTy::I32, per, Operand::I32(10)),
        ));
        if texts.is_empty() && inner.is_empty() {
            return Operand::Local(total);
        }
        // Each item's text and inner lists, row by row.
        let stride = list_stride(item);
        let (row, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(row, Expr::Op(rows)));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), n),
        );
        self.emit(Inst::BrIf(done, 1));
        for k in texts {
            let len = self.set(
                ValTy::I32,
                Expr::Load {
                    ty: MemTy::I32,
                    addr: Operand::Local(row),
                    offset: 8 * k as u32,
                },
            );
            self.emit(Inst::Set(
                total,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(total), len),
            ));
        }
        for (of, k) in inner {
            let at = self.set(
                ValTy::I32,
                Expr::Load {
                    ty: MemTy::I32,
                    addr: Operand::Local(row),
                    offset: 8 * k as u32,
                },
            );
            let count = self.set(
                ValTy::I32,
                Expr::Load {
                    ty: MemTy::I32,
                    addr: Operand::Local(row),
                    offset: 8 * (k as u32 + 1),
                },
            );
            let more = self.frame_list_size(of, at, count);
            self.emit(Inst::Set(
                total,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(total), more),
            ));
        }
        self.emit(Inst::Set(
            row,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(row),
                Operand::I32(stride as i32),
            ),
        ));
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_end();
        Operand::Local(total)
    }

    /// A paused call's frame keeps at most 16 KiB (the engine's `TASK_LOCALS_MAX`):
    /// one holding a list says so in words when it holds more [lang-core-2].
    fn frame_cap(&mut self, len: Operand, reason: String, at: TextRange) {
        let over = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GtS, ValTy::I32, len, Operand::I32(16 * 1024)),
        );
        self.fault_if(over, reason, at);
    }

    fn encode(&mut self, ty: Ty, ls: &[Local], p: Local) {
        let mut k = 0;
        for piece in Self::shape(ty) {
            match piece {
                // Not kept: the lasting id after it finds the entity again.
                Piece::Handle => k += 1,
                // Its id's two halves; the rest is found again.
                Piece::Player => {
                    self.varint_out(p, Operand::Local(ls[k + 1]), false);
                    self.varint_out(p, Operand::Local(ls[k + 2]), false);
                    k += 5;
                }
                Piece::Long => {
                    self.varint_out(p, Operand::Local(ls[k]), false);
                    k += 1;
                }
                Piece::Int => {
                    self.varint_out(p, Operand::Local(ls[k]), true);
                    k += 1;
                }
                Piece::Float => {
                    self.emit(Inst::Store {
                        ty: MemTy::F64,
                        addr: Operand::Local(p),
                        offset: 0,
                        value: Operand::Local(ls[k]),
                    });
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
                    ));
                    k += 1;
                }
                Piece::List(item) => {
                    self.encode_list(item, ls[k], ls[k + 1], p);
                    k += 2;
                }
                Piece::Map(key, value) => {
                    self.encode_list(map_row_ty(key, value), ls[k], ls[k + 1], p);
                    k += 2;
                }
                Piece::Str => {
                    let len64 = self.set(
                        ValTy::I64,
                        Expr::Un(UnOp::ExtendU, ValTy::I32, Operand::Local(ls[k + 1])),
                    );
                    let next = self.temp(ValTy::I32);
                    self.emit(Inst::Call {
                        callee: Callee::Func(VARINT_WRITE.into()),
                        args: vec![Operand::Local(p), len64],
                        results: vec![next],
                    });
                    self.emit(Inst::Copy {
                        dst: Operand::Local(next),
                        src: Operand::Local(ls[k]),
                        len: Operand::Local(ls[k + 1]),
                    });
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(
                            BinOp::Add,
                            ValTy::I32,
                            Operand::Local(next),
                            Operand::Local(ls[k + 1]),
                        ),
                    ));
                    k += 2;
                }
            }
        }
    }

    /// A list crossing a frame: its count, then each item's values as the item's
    /// type crosses [lang-core-2].
    fn encode_list(&mut self, item: Ty, rows: Local, n: Local, p: Local) {
        self.varint_out(p, Operand::Local(n), true);
        let stride = list_stride(item);
        let (row, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(row, Expr::Op(Operand::Local(rows))));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), Operand::Local(n)),
        );
        self.emit(Inst::BrIf(done, 1));
        let vals = self.load_row(item, Operand::Local(row), 0);
        let ls: Vec<Local> = flat(item).into_iter().map(|t| self.temp(t)).collect();
        for (l, v) in ls.iter().zip(vals) {
            self.emit(Inst::Set(*l, Expr::Op(v)));
        }
        self.encode(item, &ls, p);
        self.emit(Inst::Set(
            row,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(row),
                Operand::I32(stride as i32),
            ),
        ));
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_end();
    }

    /// [`Self::encode_list`]'s other half: the items into new rows of this run's.
    /// An entity or a thing that is gone drops out of the list (dec:682).
    fn decode_list(&mut self, item: Ty, rows: Local, n: Local, p: Local) {
        let count = self.varint_in(p);
        let count = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, count));
        let stride = list_stride(item);
        let bytes = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Mul,
                ValTy::I32,
                count.clone(),
                Operand::I32(stride as i32),
            ),
        );
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![bytes, Operand::I32(8)],
            results: vec![rows],
        });
        let (row, i) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Set(row, Expr::Op(Operand::Local(rows))));
        self.emit(Inst::Set(i, Expr::Op(Operand::I32(0))));
        self.emit(Inst::Set(n, Expr::Op(Operand::I32(0))));
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(i), count),
        );
        self.emit(Inst::BrIf(done, 1));
        let ls: Vec<Local> = flat(item).into_iter().map(|t| self.temp(t)).collect();
        self.decode(item, &ls, p);
        let mut keep = vec![];
        self.store_row(
            item,
            Operand::Local(row),
            0,
            ls.iter().map(|l| Operand::Local(*l)).collect(),
        );
        keep.push(Inst::Set(
            row,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(row),
                Operand::I32(stride as i32),
            ),
        ));
        keep.push(Inst::Set(
            n,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(n), Operand::I32(1)),
        ));
        if item.is_carrier() || matches!(item, Ty::Thing(_)) {
            let there = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Ne,
                    ValTy::I64,
                    Operand::Local(ls[0]),
                    Operand::I64(task_rt::GONE),
                ),
            );
            self.emit_if(there, keep, vec![]);
        } else {
            for inst in keep {
                self.emit(inst);
            }
        }
        self.emit(Inst::Set(
            i,
            Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(i), Operand::I32(1)),
        ));
        self.loop_end();
    }

    /// A map crossing a frame, read: its entries as [`Self::decode_list`] reads a
    /// list of `{ key, value }` records, into new rows after a fresh header (no
    /// loop reads them, none decoded from a part, no index) [A5; lang-core-2].
    fn decode_map_frame(&mut self, key: Ty, value: Ty, rows: Local, n: Local, p: Local) {
        use crate::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
        let row_ty = map_row_ty(key, value);
        let (plain, count) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.decode_list(row_ty, plain, count, p);
        let stride = list_stride(row_ty);
        self.emit(Inst::Set(n, Expr::Op(Operand::Local(count))));
        self.emit(Inst::Set(rows, Expr::Op(Operand::I32(0))));
        let some = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Ne,
                ValTy::I32,
                Operand::Local(count),
                Operand::I32(0),
            ),
        );
        self.out.push(Vec::new());
        let bytes = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Mul,
                ValTy::I32,
                Operand::Local(count),
                Operand::I32(stride as i32),
            ),
        );
        let size = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Add, ValTy::I32, bytes.clone(), Operand::I32(HEADER)),
        );
        let base = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![size, Operand::I32(8)],
            results: vec![base],
        });
        for (at, v) in [
            (CAP_AT, Operand::Local(count)),
            (READ_AT, Operand::I32(0)),
            (LOW_AT, Operand::I32(0)),
            (TABLE_AT, Operand::I32(0)),
        ] {
            self.emit(Inst::Store {
                ty: MemTy::I32,
                addr: Operand::Local(base),
                offset: at,
                value: v,
            });
        }
        self.emit(Inst::Store {
            ty: MemTy::I64,
            addr: Operand::Local(base),
            offset: INDEX_AT,
            value: Operand::I64(0),
        });
        self.emit(Inst::Set(
            rows,
            Expr::Bin(
                BinOp::Add,
                ValTy::I32,
                Operand::Local(base),
                Operand::I32(HEADER),
            ),
        ));
        self.emit(Inst::Copy {
            dst: Operand::Local(rows),
            src: Operand::Local(plain),
            len: bytes,
        });
        let then = self.out.pop().expect("the branch");
        self.emit_if(some, then, vec![]);
    }

    fn decode(&mut self, ty: Ty, ls: &[Local], p: Local) {
        let mut k = 0;
        // The handle the next lasting id finds.
        let mut found: Option<Local> = None;
        for piece in Self::shape(ty) {
            match piece {
                Piece::Handle => {
                    found = Some(ls[k]);
                    k += 1;
                }
                Piece::Player => {
                    for half in [k + 1, k + 2] {
                        let v = self.varint_in(p);
                        self.emit(Inst::Set(ls[half], Expr::Op(v)));
                    }
                    self.emit(Inst::Call {
                        callee: Callee::Func(task_rt::NARROWED_AGAIN.into()),
                        args: vec![Operand::Local(ls[k + 1]), Operand::Local(ls[k + 2])],
                        results: vec![ls[k], ls[k + 3], ls[k + 4]],
                    });
                    k += 5;
                }
                Piece::Long => {
                    let v = self.varint_in(p);
                    self.emit(Inst::Set(ls[k], Expr::Op(v)));
                    if let Some(handle) = found.take() {
                        self.emit(Inst::Call {
                            callee: Callee::Func(task_rt::AGAIN.into()),
                            args: vec![Operand::Local(ls[k])],
                            results: vec![handle],
                        });
                    }
                    k += 1;
                }
                Piece::Int => {
                    let v = self.varint_in(p);
                    self.emit(Inst::Set(ls[k], Expr::Un(UnOp::Wrap, ValTy::I64, v)));
                    k += 1;
                }
                Piece::Float => {
                    self.emit(Inst::Set(
                        ls[k],
                        Expr::Load {
                            ty: MemTy::F64,
                            addr: Operand::Local(p),
                            offset: 0,
                        },
                    ));
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
                    ));
                    k += 1;
                }
                Piece::List(item) => {
                    self.decode_list(item, ls[k], ls[k + 1], p);
                    k += 2;
                }
                Piece::Map(key, value) => {
                    self.decode_map_frame(key, value, ls[k], ls[k + 1], p);
                    k += 2;
                }
                Piece::Str => {
                    // Its length as the encoder wrote it: a plain varint, as
                    // postcard writes one (lang-core-2 found it read unzigzagged,
                    // which halved every string kept across a wait).
                    let n = self.varint_in_plain(p);
                    let n32 = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, n));
                    self.emit(Inst::Set(ls[k], Expr::Op(Operand::Local(p))));
                    self.emit(Inst::Set(ls[k + 1], Expr::Op(n32.clone())));
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), n32),
                    ));
                    k += 2;
                }
            }
        }
    }

    /// Pause at site `k`: this call's live values into its frame, the frame pushed,
    /// and leave saying so. The wake was set by the caller of this.
    fn suspend_at(&mut self, k: u32) {
        let (fid, site) = {
            let r = self.res.as_ref().expect("resumable");
            let s = &r.analysis.sites[k as usize - 1];
            (r.fid, s.clone())
        };
        // Room: 10 bytes a varint, 8 a float, 10 and its bytes a string.
        let mut fixed = 0i32;
        let mut strings = Vec::new();
        let mut lists = Vec::new();
        let lives: Vec<(Ty, Vec<Local>)> = site.live.iter().map(|l| self.live_slots(*l)).collect();
        for (ty, ls) in &lives {
            let mut j = 0;
            for piece in Self::shape(*ty) {
                match piece {
                    Piece::Handle => j += 1,
                    Piece::Player => {
                        fixed += 20;
                        j += 5;
                    }
                    Piece::List(item) => {
                        lists.push((item, ls[j], ls[j + 1]));
                        j += 2;
                    }
                    Piece::Map(k, v) => {
                        lists.push((map_row_ty(k, v), ls[j], ls[j + 1]));
                        j += 2;
                    }
                    Piece::Long | Piece::Int => {
                        fixed += 10;
                        j += 1;
                    }
                    Piece::Float => {
                        fixed += 8;
                        j += 1;
                    }
                    Piece::Str => {
                        fixed += 10;
                        strings.push(ls[j + 1]);
                        j += 2;
                    }
                }
            }
        }
        let size = self.temp(ValTy::I32);
        self.emit(Inst::Set(size, Expr::Op(Operand::I32(fixed.max(1)))));
        for s in strings {
            self.emit(Inst::Set(
                size,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    Operand::Local(size),
                    Operand::Local(s),
                ),
            ));
        }
        let holds_list = !lists.is_empty();
        for (item, rows, n) in lists {
            let more = self.frame_list_size(item, Operand::Local(rows), Operand::Local(n));
            self.emit(Inst::Set(
                size,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(size), more),
            ));
        }
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::Local(size), Operand::I32(8)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        for (ty, ls) in &lives {
            self.encode(*ty, ls, p);
        }
        let len = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Local(p),
                Operand::Local(buf),
            ),
        );
        if holds_list {
            self.frame_cap(
                len.clone(),
                "what this call keeps across the wait takes more than 16 KiB, the most a paused call keeps"
                    .into(),
                site.range,
            );
        }
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::PUSH_FRAME.into()),
            args: vec![
                Operand::I32(fid as i32),
                Operand::I32(site.id as i32),
                Operand::I64(site.layout as i64),
                Operand::Local(buf),
                len,
            ],
            results: vec![],
        });
        self.leave(1);
    }

    /// At a resumed site: a cancelled task runs its `defer`s here and ends [H5].
    fn cancel_check(&mut self) {
        let c = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::CANCELLING.into()),
            args: vec![],
            results: vec![c],
        });
        self.out.push(Vec::new());
        self.run_all_defers();
        self.leave(2);
        let then = self.out.pop().expect("the cancel");
        self.emit_if(Operand::Local(c), then, vec![]);
    }

    fn rs_is(&mut self, k: u32) -> Operand {
        let rs = self.res.as_ref().expect("resumable").rs;
        self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(rs),
                Operand::I32(k as i32),
            ),
        )
    }

    fn clear_rs(&mut self) {
        let rs = self.res.as_ref().expect("resumable").rs;
        self.emit(Inst::Set(rs, Expr::Op(Operand::I32(0))));
    }

    fn now(&mut self) -> Operand {
        let t = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::NOW.into()),
            args: vec![],
            results: vec![t],
        });
        Operand::Local(t)
    }

    /// The tick a time from now is due.
    fn due_in(&mut self, secs: Operand) -> Operand {
        let n = self.now();
        let t = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::TICKS.into()),
            args: vec![secs],
            results: vec![t],
        });
        self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Add, ValTy::I64, n, Operand::Local(t)),
        )
    }

    /// The parts of this entity a `wait until c` is woken by, when the host can
    /// wake a paused call on a change and `c` reads only its unit's state
    /// ([`patina_sema::thir::watched_reads`]) [I5]: their type ids, in order.
    fn watches(&self, c: &TE) -> Option<Vec<u64>> {
        let parts = self.names.watch_parts.get(self.unit)?;
        let read = patina_sema::thir::watched_reads(c)?;
        let mut out = std::collections::BTreeSet::new();
        for v in read.vars {
            out.insert((*parts.vars.get(v)?)?);
        }
        if !read.settings.is_empty() {
            out.insert(parts.settings?);
        }
        Some(out.into_iter().collect())
    }

    fn wake_set(&mut self, at: Operand, every: Operand) {
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::WAKE_SET.into()),
            args: vec![at, every],
            results: vec![],
        });
    }

    /// A statement holding sites.
    fn stmt_sites(&mut self, s: &Stmt) {
        // A context block holds no sites: code that waits can't open one (Manifold's
        // `server { }` stands only in a predicted handler, which never waits).
        if let Stmt::Context { .. } = s {
            return self.stmt_plain(s);
        }
        self.emit_pos(s.range());
        match s {
            Stmt::Context { .. } => {}
            Stmt::Let { .. } => self.sites_let(s),
            Stmt::Assign { .. } => self.sites_assign(s),
            Stmt::Expr(..) => self.sites_expr(s),
            Stmt::Return { .. } => self.sites_return(s),
            Stmt::If { .. } => self.sites_if(s),
            Stmt::IfLet { .. } => self.sites_if_let(s),
            Stmt::While { .. } => self.sites_while(s),
            Stmt::For { .. } => self.sites_for(s),
            Stmt::MapSet { .. } => self.sites_map_set(s),
            // A loop over a list or a map holds no site: the checker refuses a
            // wait in it.
            Stmt::ForIn { .. }
            | Stmt::ForMap { .. }
            | Stmt::ForMapAt { .. }
            | Stmt::Defer { .. }
            | Stmt::Emit { .. }
            | Stmt::Fail { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => self.stmt_plain(s),
        }
    }

    fn sites_let(&mut self, s: &Stmt) {
        let Stmt::Let { local, init, .. } = s else {
            unreachable!("`sites_let` lowers its own kind")
        };
        let v = self.site_expr(init);
        self.bind(*local, v);
    }

    fn sites_assign(&mut self, s: &Stmt) {
        let Stmt::Assign {
            place, op, value, ..
        } = s
        else {
            unreachable!("`sites_assign` lowers its own kind")
        };
        // The place is read once the call or wait has come back.
        let v = self.site_expr(value);
        let new = self.assigned(*place, *op, value, v);
        self.write_place(*place, new);
    }

    /// `listings[id] = value` where the value is a call that waits: the key is
    /// worked out once it has come back, as an assignment's place is read.
    fn sites_map_set(&mut self, s: &Stmt) {
        let Stmt::MapSet {
            var, key, value, ..
        } = s
        else {
            unreachable!("`sites_map_set` lowers its own kind")
        };
        let v = self.site_expr(value);
        let k = self.expr(key);
        let said = (self.key_text(key), s.range());
        self.map_put(*var, k, v, said);
    }

    fn sites_expr(&mut self, s: &Stmt) {
        let Stmt::Expr(e) = s else {
            unreachable!("`sites_expr` lowers its own kind")
        };
        self.site_expr(e);
    }

    fn sites_return(&mut self, s: &Stmt) {
        let Stmt::Return { value, .. } = s else {
            unreachable!("`sites_return` lowers its own kind")
        };
        let v = match value {
            Some(v) => self.site_expr(v),
            None => vec![],
        };
        self.ret(v);
    }

    fn sites_if(&mut self, s: &Stmt) {
        let Stmt::If {
            cond,
            then,
            otherwise,
            ..
        } = s
        else {
            unreachable!("`sites_if` lowers its own kind")
        };
        let (a, b) = self.sites_in_block(then, None);
        let c = self.temp(ValTy::I32);
        let running = self.running();
        self.out.push(Vec::new());
        self.plain += 1;
        let x = self.expr(cond);
        self.plain -= 1;
        self.emit(Inst::Set(c, Expr::Op(x[0].clone())));
        let when_running = self.out.pop().expect("the condition");
        self.out.push(Vec::new());
        let into = self.resuming_in(a, b);
        self.emit(Inst::Set(c, Expr::Op(into)));
        let when_resuming = self.out.pop().expect("the resume");
        self.emit_if(running, when_running, when_resuming);
        let then = self.statements(then);
        let otherwise = self.statements(otherwise);
        self.emit_if(Operand::Local(c), then, otherwise);
    }

    fn sites_if_let(&mut self, s: &Stmt) {
        let Stmt::IfLet {
            local,
            value,
            with,
            then,
            otherwise,
            ..
        } = s
        else {
            unreachable!("`sites_if_let` lowers its own kind")
        };
        let (a, b) = self.sites_in_block(then, None);
        let c = self.temp(ValTy::I32);
        let running = self.running();
        self.out.push(Vec::new());
        self.plain += 1;
        let v = self.expr(value);
        let (some, inner) = self.let_some(value.ty, v, with);
        self.emit(Inst::Set(c, Expr::Op(some)));
        self.bind(*local, inner);
        self.plain -= 1;
        let when_running = self.out.pop().expect("the value");
        self.out.push(Vec::new());
        let into = self.resuming_in(a, b);
        self.emit(Inst::Set(c, Expr::Op(into)));
        let when_resuming = self.out.pop().expect("the resume");
        self.emit_if(running, when_running, when_resuming);
        let then = self.statements(then);
        let otherwise = self.statements(otherwise);
        self.emit_if(Operand::Local(c), then, otherwise);
    }

    fn sites_while(&mut self, s: &Stmt) {
        let Stmt::While {
            cond, body, step, ..
        } = s
        else {
            unreachable!("`sites_while` lowers its own kind")
        };
        let labels = self.loop_labels(body);
        self.out.push(Vec::new());
        self.while_test_running(cond);
        self.loop_body(body, labels);
        for st in step {
            self.stmt(st);
        }
        self.loop_close(labels);
    }

    /// A `while`'s test in a function that waits: made when running, skipped by a
    /// resume into the body (the next pass makes it).
    fn while_test_running(&mut self, cond: &TE) {
        let running = self.running();
        self.out.push(Vec::new());
        self.plain += 1;
        // In the `if`: 0 is the if, 1 the loop, 2 the block around it.
        self.while_test(cond, 2);
        self.plain -= 1;
        let check = self.out.pop().expect("the check");
        self.emit_if(running, check, vec![]);
    }

    fn sites_for(&mut self, s: &Stmt) {
        let Stmt::For {
            local,
            items,
            body,
            range,
        } = s
        else {
            unreachable!("`sites_for` lowers its own kind")
        };
        let i = self.for_slots[&range.start];
        let labels = self.loop_labels(body);
        self.for_head_running(range.start, *local, items, i);
        self.loop_body(body, labels);
        self.for_next(i, labels);
    }

    /// [`Lw::for_head`] in a function that waits: each part is made when running,
    /// and skipped by a resume into the body.
    fn for_head_running(&mut self, key: u32, local: LocalId, items: &[TE], i: Local) {
        let running = self.running();
        // Reaching the loop: its place, and its items. A resume inside the
        // loop has both from the frame.
        self.out.push(Vec::new());
        self.emit(Inst::Set(i, Expr::Op(Operand::I64(0))));
        self.plain += 1;
        self.for_items_first(key, items);
        self.plain -= 1;
        let reached = self.out.pop().expect("the loop's start");
        self.emit_if(running, reached, vec![]);
        self.out.push(Vec::new());
        let running = self.running();
        self.out.push(Vec::new());
        let done = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::GeS,
                ValTy::I64,
                Operand::Local(i),
                Operand::I64(items.len() as i64),
            ),
        );
        self.emit(Inst::BrIf(done, 2));
        self.plain += 1;
        self.for_item(key, local, items, i);
        self.plain -= 1;
        let check = self.out.pop().expect("the check");
        self.emit_if(running, check, vec![]);
    }

    /// An expression at a statement's top that holds sites: a wait, a call that
    /// waits, a `match` whose arms wait.
    fn site_expr(&mut self, e: &TE) -> Vec<Operand> {
        // A list kept across a wait may be held by the paused call's frame.
        self.disown_all();
        match &e.kind {
            // A fill's failure handled where it stands [world-fill].
            TK::OrElse { value: x, .. }
            | TK::OrExit { value: x, .. }
            | TK::Match { scrutinee: x, .. }
                if suspend::is_job_wait(x) =>
            {
                self.site_fill_handled(e)
            }
            TK::OrElse { value: x, .. }
            | TK::OrExit { value: x, .. }
            | TK::OptOr { value: x, .. }
            | TK::OptExit { value: x, .. }
                if suspend::is_handled_wait(x) =>
            {
                self.site_handled(e)
            }
            TK::Wait(..) => self.site_wait(e),
            TK::Call {
                qualified: _,
                args: _,
                waits: Some(..),
                ..
            } => self.site_call(e),
            TK::RemoteCall {
                waits: Some(..), ..
            } => self.site_remote_wait(e),
            TK::Match { .. } => self.site_match(e),
            _ => self.expr(e),
        }
    }

    fn site_wait(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Wait(w) = &e.kind else {
            unreachable!("`site_wait` lowers its own kind")
        };
        match &w.kind {
            WaitKind::Time(x) => {
                let k = self.site_at(e);
                let is = self.rs_is(k);
                self.out.push(Vec::new());
                self.clear_rs();
                self.cancel_check();
                let resumed = self.out.pop().expect("the resume");
                self.out.push(Vec::new());
                self.plain += 1;
                let secs = self.expr(x);
                self.plain -= 1;
                let due = self.due_in(secs[0].clone());
                self.wake_set(due, Operand::I32(0));
                self.suspend_at(k);
                let pause = self.out.pop().expect("the pause");
                self.emit_if(is, resumed, pause);
                vec![]
            }
            WaitKind::Until(x) => {
                let k = self.site_at(e);
                // block { loop { if rs == k { rs = 0; cancel? } else { if c leave; pause } again } }
                self.out.push(Vec::new());
                let is = self.rs_is(k);
                self.out.push(Vec::new());
                self.clear_rs();
                self.cancel_check();
                let resumed = self.out.pop().expect("the resume");
                self.out.push(Vec::new());
                self.plain += 1;
                let c = self.expr(x);
                self.plain -= 1;
                self.emit(Inst::BrIf(c[0].clone(), 2));
                // Rechecked when a part it reads changes, if the host can say;
                // every tick if not [I5; dec:502-505].
                match self.watches(x) {
                    Some(parts) => {
                        self.wake_set(Operand::I64(-1), Operand::I32(0));
                        for p in parts {
                            self.emit(Inst::Call {
                                callee: Callee::Func(task_rt::WATCH.into()),
                                args: vec![Operand::Local(SELF_ID), Operand::I64(p as i64)],
                                results: vec![],
                            });
                        }
                    }
                    None => self.wake_set(Operand::I64(-1), Operand::I32(1)),
                }
                self.suspend_at(k);
                let pause = self.out.pop().expect("the pause");
                self.emit_if(is, resumed, pause);
                self.emit(Inst::Br(0));
                let l = self.out.pop().expect("the loop");
                self.emit_loop(l);
                vec![]
            }
            WaitKind::First(arms) => self.race(e, arms),
            WaitKind::Event(ev) => self.site_event(e, ev),
            WaitKind::Job(call) => self.site_fill(e, call),
        }
    }

    /// `wait world.fill(…) ?? d`, `?? return` or `match wait world.fill(…) { … }`:
    /// the fill's site, then the rest as it always is [world-fill]. Out of line, so
    /// the dispatcher's frame stays small (call K).
    #[inline(never)]
    fn site_fill_handled(&mut self, e: &TE) -> Vec<Operand> {
        let (TK::OrElse { value: x, .. }
        | TK::OrExit { value: x, .. }
        | TK::Match { scrutinee: x, .. }) = &e.kind
        else {
            unreachable!("`site_fill_handled` lowers a fill's `??` or `match`")
        };
        // The fill's site, then the `??` or `match` on its values.
        let v = self.site_wait(x);
        match &e.kind {
            TK::OrElse { .. } => self.fill_or_else(e, v),
            TK::OrExit { .. } => self.fill_or_exit(e, v),
            _ => self.fill_match(e, v),
        }
    }

    /// `wait x ?? d`, `wait x ?? return` and `slow() ?? d`: the wait's site, then
    /// the `??` on what it gives, as on any value [decided by the owner,
    /// 2026-11-20]. Out of line (call K).
    #[inline(never)]
    fn site_handled(&mut self, e: &TE) -> Vec<Operand> {
        let (TK::OrElse { value: x, .. }
        | TK::OrExit { value: x, .. }
        | TK::OptOr { value: x, .. }
        | TK::OptExit { value: x, .. }) = &e.kind
        else {
            unreachable!("`site_handled` lowers a wait's `??`")
        };
        let v = self.site_expr(x);
        match &e.kind {
            TK::OrElse { .. } => self.fill_or_else(e, v),
            TK::OrExit { .. } => self.fill_or_exit(e, v),
            TK::OptOr { .. } => self.opt_or_given(e, v),
            _ => self.opt_exit_given(e, v),
        }
    }

    /// [`Self::expr_or_else`] over a fill waited for, its values `v` given by its
    /// site [world-fill]. A copy, so the plain path's frames stay as they were
    /// (call K).
    fn fill_or_else(&mut self, e: &TE, v: Vec<Operand>) -> Vec<Operand> {
        let TK::OrElse { default, .. } = &e.kind else {
            unreachable!("`fill_or_else` lowers a fill's `??`")
        };
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let failed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
        );
        self.out.push(Vec::new());
        let d = self.expr(default);
        for (o, x) in outs.iter().zip(d) {
            self.emit(Inst::Set(*o, Expr::Op(x)));
        }
        let then = self.out.pop().expect("the branch");
        let otherwise = outs
            .iter()
            .zip(v[1..].iter())
            .map(|(o, x)| Inst::Set(*o, Expr::Op(x.clone())))
            .collect();
        self.emit_if(failed, then, otherwise);
        outs.into_iter().map(Operand::Local).collect()
    }

    /// [`Self::expr_or_exit`] over a fill waited for [world-fill].
    fn fill_or_exit(&mut self, e: &TE, v: Vec<Operand>) -> Vec<Operand> {
        let TK::OrExit { value, exit } = &e.kind else {
            unreachable!("`fill_or_exit` lowers a fill's `?? return`")
        };
        let failed = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
        );
        let then = self.statements(std::slice::from_ref(exit));
        self.emit_if(failed, then, vec![]);
        // The success alone: what a failure carries is the way out's to drop.
        let n = flat(value.ty).len();
        v[1..1 + n].to_vec()
    }

    /// [`Self::expr_match`] over a fill waited for: its status chooses the arm, and
    /// its failure carries `FillError`'s values [world-fill].
    fn fill_match(&mut self, e: &TE, v: Vec<Operand>) -> Vec<Operand> {
        let TK::Match { scrutinee, arms } = &e.kind else {
            unreachable!("`fill_match` lowers a match over a fill")
        };
        let optional = Self::optional_subject(scrutinee);
        let (sel, rest) = self.match_subject_of(scrutinee.ty, v.clone(), arms, optional, true);
        let inside = self.inside(scrutinee, v);
        let values = self.fill_arm_values(scrutinee, &rest, &inside);
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        if arms
            .iter()
            .any(|a| a.guard.is_some() || !a.binds.is_empty())
        {
            self.match_guarded(arms, &sel, &values, &outs, optional);
            return outs.into_iter().map(Operand::Local).collect();
        }
        // Arms in order, each an `if` around the ones after it.
        let mut chain: Vec<Inst> = Vec::new();
        for arm in arms.iter().rev() {
            let body = self.match_arm(arm, &values, &outs);
            chain = self.match_chain(&arm.pat, &sel, body, chain, optional);
        }
        self.emit_all(chain);
        outs.into_iter().map(Operand::Local).collect()
    }

    /// [`Self::arm_values`] for a fill's failure [world-fill]: its success, then what
    /// `FillError` carries.
    fn fill_arm_values(&self, scrutinee: &TE, rest: &[Operand], whole: &[Operand]) -> ArmValues {
        let n = flat(scrutinee.ty).len();
        let cases = self.fill_fails(scrutinee).unwrap_or(scrutinee.ty);
        (
            cases,
            rest[..n].to_vec(),
            rest[n..].to_vec(),
            whole.to_vec(),
        )
    }

    /// `wait world.fill(area, with: @kind)` [B6; world-fill]. Starting, the mod's
    /// glue asks the engine to fill (the job's glue, [`Names::edits`]: the area's
    /// flat values, the block's key): a refusal is the wait's failure at once, else the job is kept and the
    /// call pauses on `(job, <its event>)` (I4c's `on_event`; Manifold's
    /// `World.fill_done`). Resumed with that event, the job's reader of its end
    /// ([`JobStart::done`]) gives the count changed or the failure; a resume of
    /// anything else pauses again. Gives the status (-1 a success, else
    /// the `FillError` case), the count and what the failure carries.
    fn site_fill(&mut self, e: &TE, call: &TE) -> Vec<Operand> {
        let k = self.site_at(e);
        let job = self
            .res
            .as_ref()
            .and_then(|r| r.hidden.get(&Hidden::FillJob(e.range.start)).copied());
        let fails = self.fill_fails(e);
        // What it gives: the count, or an `Edit` (the count, then its job) [TIER-2 A6].
        let gives = flat(e.ty).len();
        let mut tys = vec![ValTy::I32];
        tys.extend(flat(e.ty));
        tys.extend(fail_flat(fails));
        let outs: Vec<Local> = tys.into_iter().map(|t| self.temp(t)).collect();
        let done = self.temp(ValTy::I32);
        self.emit(Inst::Set(done, Expr::Op(Operand::I32(0))));
        let start = match &call.kind {
            TK::HostCall { binding, .. } => self
                .names
                .edits
                .iter()
                .find(|(b, _)| b == binding)
                .map(|(_, j)| j.clone()),
            _ => None,
        };
        let (Some(job), Some(start)) = (job, start) else {
            self.emit(Inst::Trap);
            return outs.into_iter().map(Operand::Local).collect();
        };
        let key = Operand::I64(Self::event_key(&start.event));
        let is = self.rs_is(k);
        // -- resumed: the fill done, or something else --
        self.out.push(Vec::new());
        self.clear_rs();
        self.cancel_check();
        let (taken, ptr, len) = (
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
        );
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::TAKE_EVENT.into()),
            args: vec![key.clone(), Operand::Local(job)],
            results: vec![taken, ptr, len],
        });
        // The count, then, for an `Edit`, its job; then the failure's values.
        let mut done_outs = vec![outs[0], outs[1]];
        done_outs.extend(outs[1 + gives..].iter().copied());
        let mut on_done = vec![Inst::Call {
            callee: Callee::Func(start.done.clone()),
            args: vec![Operand::Local(ptr), Operand::Local(len)],
            results: done_outs,
        }];
        if gives == 2 {
            on_done.push(Inst::Set(outs[2], Expr::Op(Operand::Local(job))));
        }
        on_done.push(Inst::Set(done, Expr::Op(Operand::I32(1))));
        self.emit_if(Operand::Local(taken), on_done, vec![]);
        let resumed = self.out.pop().expect("the resume");
        // -- starting: the edit asked for --
        self.out.push(Vec::new());
        self.plain += 1;
        let mut args = Vec::new();
        let mut glue = String::new();
        if let TK::HostCall {
            binding,
            receiver,
            args: given,
            ..
        } = &call.kind
            && let Some((_, job)) = self.names.edits.iter().find(|(b, _)| b == binding)
        {
            glue.clone_from(&job.glue);
            // A revert's edit is its receiver [TIER-2 A6].
            if job.receiver {
                args.extend(self.expr(receiver));
            }
            for a in given {
                args.extend(self.expr(a));
            }
        }
        self.plain -= 1;
        let asked = self.temp(ValTy::I64);
        let mut results = vec![outs[0], asked];
        results.extend(outs[1 + gives..].iter().copied());
        self.emit(Inst::Call {
            callee: Callee::Func(glue),
            args,
            results,
        });
        let refused = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Ne,
                ValTy::I32,
                Operand::Local(outs[0]),
                Operand::I32(-1),
            ),
        );
        self.emit_if(
            refused,
            vec![Inst::Set(done, Expr::Op(Operand::I32(1)))],
            vec![Inst::Set(job, Expr::Op(Operand::Local(asked)))],
        );
        let start = self.out.pop().expect("the start");
        self.emit_if(is, resumed, start);
        // -- not over: pause --
        self.out.push(Vec::new());
        self.wake_set(Operand::I64(-1), Operand::I32(0));
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::ON_EVENT.into()),
            args: vec![Operand::Local(job), key],
            results: vec![],
        });
        self.suspend_at(k);
        let pause = self.out.pop().expect("the pause");
        let not_done = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(done)),
        );
        self.emit_if(not_done, pause, vec![]);
        outs.into_iter().map(Operand::Local).collect()
    }

    /// The key the engine knows an event by: FNV-1a 64 of its name [I4c].
    fn event_key(name: &str) -> i64 {
        patina_host::fnv1a(name.as_bytes(), patina_host::FNV_OFFSET) as i64
    }

    /// Whether this resume came of event `ev` (about the entity in `on`, if any):
    /// its values' flat values when it did ([`task_rt::TAKE_EVENT`], then its
    /// decoder). Gives the flag and the values.
    fn take_event(
        &mut self,
        ev: &patina_sema::thir::EventWait,
        on: Option<Local>,
    ) -> (Local, Vec<Local>) {
        let taken = self.temp(ValTy::I32);
        let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::TAKE_EVENT.into()),
            args: vec![
                Operand::I64(Self::event_key(&ev.name)),
                on.map_or(Operand::I64(0), Operand::Local),
            ],
            results: vec![taken, ptr, len],
        });
        let it = self.temp(ValTy::I32);
        self.emit(Inst::Set(it, Expr::Op(Operand::I32(0))));
        let vals: Vec<Local> = ev
            .values
            .iter()
            .flat_map(|t| flat(*t))
            .map(|t| self.temp(t))
            .collect();
        let mut results = vec![it];
        results.extend(vals.iter().copied());
        self.emit_if(
            Operand::Local(taken),
            vec![Inst::Call {
                callee: Callee::Func(format!("{}{}", task_rt::EVENT_TAKE, ev.decoder)),
                args: vec![Operand::Local(ptr), Operand::Local(len)],
                results,
            }],
            vec![],
        );
        (it, vals)
    }

    /// `wait e` [T6; I4c]: paused on the event (and on its entity being gone, for an
    /// entity value; and on a time, for `at_most:`) until it comes. A resume that is
    /// none of those pauses again. It gives the event's values; optional ones when
    /// it may not come, `none` (or `false`) when the entity is gone or the time ran
    /// out.
    fn site_event(&mut self, e: &TE, ev: &patina_sema::thir::EventWait) -> Vec<Operand> {
        let k = self.site_at(e);
        let key = e.range.start;
        let hidden = |s: &Self, h: Hidden| s.res.as_ref().and_then(|r| r.hidden.get(&h).copied());
        let on = hidden(self, Hidden::EventOn(key));
        let due = hidden(self, Hidden::EventDue(key));
        let optional = ev.on.is_some() || ev.limit.is_some();
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let done = self.temp(ValTy::I32);
        self.emit(Inst::Set(done, Expr::Op(Operand::I32(0))));
        let set_outs = |vals: Vec<Operand>| -> Vec<Inst> {
            outs.iter()
                .zip(vals)
                .map(|(o, v)| Inst::Set(*o, Expr::Op(v)))
                .collect()
        };
        let is = self.rs_is(k);
        // -- resumed: the event, its entity gone, or the time out --
        self.out.push(Vec::new());
        self.clear_rs();
        self.cancel_check();
        let (it, vals) = self.take_event(ev, on);
        let vals: Vec<Operand> = vals.into_iter().map(Operand::Local).collect();
        let came = match (optional, e.ty) {
            (true, Ty::Bool) => vec![Operand::I32(1)],
            (true, t) => some_of(t.inner().unwrap_or(t), vals),
            (false, _) => vals,
        };
        let mut then = set_outs(came);
        then.push(Inst::Set(done, Expr::Op(Operand::I32(1))));
        self.emit_if(Operand::Local(it), then, vec![]);
        let missed = match e.ty {
            Ty::Bool => vec![Operand::I32(0)],
            t => none_of(t),
        };
        if let Some(id) = on {
            let h = self.temp(ValTy::I64);
            self.out.push(Vec::new());
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::AGAIN.into()),
                args: vec![Operand::Local(id)],
                results: vec![h],
            });
            let gone = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I64,
                    Operand::Local(h),
                    Operand::I64(task_rt::GONE),
                ),
            );
            let mut then = set_outs(missed.clone());
            then.push(Inst::Set(done, Expr::Op(Operand::I32(1))));
            self.emit_if(gone, then, vec![]);
            let check = self.out.pop().expect("the gone check");
            let not_done = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(done)),
            );
            self.emit_if(not_done, check, vec![]);
        }
        if let Some(d) = due {
            let now = self.now();
            let out_of_time = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::GeS, ValTy::I64, now, Operand::Local(d)),
            );
            let not_done = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(done)),
            );
            let both = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::And, ValTy::I32, out_of_time, not_done),
            );
            let mut then = set_outs(missed);
            then.push(Inst::Set(done, Expr::Op(Operand::I32(1))));
            self.emit_if(both, then, vec![]);
        }
        let resumed = self.out.pop().expect("the resume");
        // -- starting: the entity's lasting id and when the limit runs out --
        self.out.push(Vec::new());
        self.plain += 1;
        if let (Some(x), Some(id)) = (&ev.on, on) {
            let v = self.expr(x);
            if let Some(lasting) = v.get(1) {
                self.emit(Inst::Set(id, Expr::Op(lasting.clone())));
            }
        }
        if let (Some(x), Some(d)) = (&ev.limit, due) {
            let secs = self.expr(x);
            let at = self.due_in(secs[0].clone());
            self.emit(Inst::Set(d, Expr::Op(at)));
        }
        self.plain -= 1;
        let start = self.out.pop().expect("the start");
        self.emit_if(is, resumed, start);
        // -- not over: pause --
        self.out.push(Vec::new());
        self.wake_set(
            due.map_or(Operand::I64(-1), Operand::Local),
            Operand::I32(0),
        );
        let entity = on.map_or(Operand::Local(SELF_ID), Operand::Local);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::ON_EVENT.into()),
            args: vec![entity, Operand::I64(Self::event_key(&ev.name))],
            results: vec![],
        });
        if let Some(id) = on {
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::GONE_ON.into()),
                args: vec![Operand::Local(id)],
                results: vec![],
            });
        }
        self.suspend_at(k);
        let pause = self.out.pop().expect("the pause");
        let not_done = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(done)),
        );
        self.emit_if(not_done, pause, vec![]);
        outs.into_iter().map(Operand::Local).collect()
    }

    /// A race's event arms about entity values: each entity's lasting id, kept
    /// when the race starts [I4c].
    fn race_event_starts(&mut self, arms: &[patina_sema::thir::RaceArm], key: u32) {
        self.plain += 1;
        for (i, a) in arms.iter().enumerate() {
            if let Trigger::Event(ev) = &a.trigger
                && let Some(x) = &ev.on
                && let Some(id) = self
                    .res
                    .as_ref()
                    .and_then(|r| r.hidden.get(&Hidden::RaceEventOn(key, i as u32)).copied())
            {
                let v = self.expr(x);
                if let Some(lasting) = v.get(1) {
                    self.emit(Inst::Set(id, Expr::Op(lasting.clone())));
                }
            }
        }
        self.plain -= 1;
    }

    /// A race's pause also waits for its event arms' events [I4c].
    fn race_event_wake(&mut self, arms: &[patina_sema::thir::RaceArm], key: u32) {
        for (i, a) in arms.iter().enumerate() {
            if let Trigger::Event(ev) = &a.trigger {
                let entity = self
                    .res
                    .as_ref()
                    .and_then(|r| r.hidden.get(&Hidden::RaceEventOn(key, i as u32)).copied())
                    .map_or(Operand::Local(SELF_ID), Operand::Local);
                self.emit(Inst::Call {
                    callee: Callee::Func(task_rt::ON_EVENT.into()),
                    args: vec![entity, Operand::I64(Self::event_key(&ev.name))],
                    results: vec![],
                });
            }
        }
    }

    /// A race that resolved in a mod that waits for events: the events its calls
    /// paused on are no longer waited for [I4c].
    fn race_events_clear(&mut self, arms: &[patina_sema::thir::RaceArm]) {
        if self.names.event_waits && arms.iter().any(|a| matches!(a.trigger, Trigger::Call(_))) {
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::EVENTS_CLEAR.into()),
                args: vec![],
                results: vec![],
            });
        }
    }

    /// A call of a dependency's function that waits [X4, M3; crossmod-1 W]: made
    /// through the host's `call-waiting`, which answers at once or with the signal
    /// key the result comes on. Then the task pauses on that key, which its frame
    /// keeps, and the resume reads the result the signal brought.
    fn site_remote_wait(&mut self, e: &TE) -> Vec<Operand> {
        let TK::RemoteCall {
            entity,
            qualified,
            args,
            fails,
            waits: Some(_),
            ..
        } = &e.kind
        else {
            unreachable!("`site_remote_wait` lowers its own kind")
        };
        let k = self.site_at(e);
        let key = self
            .res
            .as_ref()
            .and_then(|r| r.hidden.get(&Hidden::CallKey(e.range.start)).copied())
            .expect("a waiting call keeps its key");
        let outs: Vec<Local> = flat_result(e.ty, *fails)
            .into_iter()
            .map(|t| self.temp(t))
            .collect();
        let done = self.temp(ValTy::I32);
        self.emit(Inst::Set(done, Expr::Op(Operand::I32(0))));
        let is = self.rs_is(k);
        // -- resumed: the signal, with the result --
        self.out.push(Vec::new());
        self.clear_rs();
        self.cancel_check();
        let (taken, ptr, len) = (
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
            self.temp(ValTy::I32),
        );
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::TAKE_SIGNAL.into()),
            args: vec![Operand::Local(key)],
            results: vec![taken, ptr, len],
        });
        let then = vec![
            Inst::Call {
                callee: Callee::Func(crate::remote_answer_entry(qualified)),
                args: vec![Operand::Local(ptr), Operand::Local(len)],
                results: outs.clone(),
            },
            Inst::Set(done, Expr::Op(Operand::I32(1))),
        ];
        self.emit_if(Operand::Local(taken), then, vec![]);
        let resumed = self.out.pop().expect("the resume");
        // -- starting: the call --
        self.out.push(Vec::new());
        self.plain += 1;
        let mut flat_args = self.expr(entity);
        for a in args {
            flat_args.extend(self.expr(a));
        }
        self.plain -= 1;
        if self.names.answered_in_task.contains(qualified) {
            // The mod's own function on another entity [M3; patina-1.0.md 166]: its
            // task is started here, `F~begin` run on that entity through its remote
            // entry, and the call waits on the task's key, as a call across mods
            // waits on the key the host answers. A function that waits always
            // answers from its task, so nothing is answered yet.
            let begin = patina_sema::waiting::begin_name(qualified);
            let mut guard_args = vec![Operand::Local(SELF_HANDLE), flat_args[0].clone()];
            if self.names.framed_guards.contains(&begin) {
                guard_args.insert(0, Operand::Local(CTX));
            }
            let guarded = self.frames_guard(crate::remote_guard(&begin), guard_args);
            let task = self.temp(ValTy::I64);
            self.emit(Inst::Call {
                callee: Callee::Func(crate::remote_entry(&begin)),
                args: flat_args,
                results: vec![task],
            });
            self.frames_unguard(guarded);
            // `call_key(task)`: the task's id with the host's key bit.
            let k = self.set(
                ValTy::I64,
                Expr::Bin(
                    BinOp::Or,
                    ValTy::I64,
                    Operand::Local(task),
                    Operand::I64(i64::MIN),
                ),
            );
            self.emit(Inst::Set(key, Expr::Op(k)));
        } else {
            let mut guard_args = vec![Operand::Local(SELF_HANDLE), flat_args[0].clone()];
            if self.names.framed_guards.contains(qualified) {
                guard_args.insert(0, Operand::Local(CTX));
            }
            let guarded = self.frames_guard(crate::remote_guard(qualified), guard_args);
            let (waiting, at) = (self.temp(ValTy::I32), self.temp(ValTy::I64));
            let mut results = vec![waiting, at];
            results.extend(outs.iter().copied());
            self.emit(Inst::Call {
                callee: Callee::Func(crate::remote_wait_entry(qualified)),
                args: flat_args,
                results,
            });
            self.frames_unguard(guarded);
            self.emit_if(
                Operand::Local(waiting),
                vec![Inst::Set(key, Expr::Op(Operand::Local(at)))],
                vec![Inst::Set(done, Expr::Op(Operand::I32(1)))],
            );
        }
        let start = self.out.pop().expect("the start");
        self.emit_if(is, resumed, start);
        // -- not answered yet: pause on the key --
        self.out.push(Vec::new());
        self.wake_set(Operand::I64(-1), Operand::I32(0));
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::ON_SIGNAL.into()),
            args: vec![Operand::Local(key)],
            results: vec![],
        });
        self.suspend_at(k);
        let pause = self.out.pop().expect("the pause");
        let not_done = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(done)),
        );
        self.emit_if(not_done, pause, vec![]);
        outs.into_iter().map(Operand::Local).collect()
    }

    fn site_call(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Call {
            qualified,
            args,
            waits: Some(_),
            ..
        } = &e.kind
        else {
            unreachable!("`site_call` lowers its own kind")
        };
        let k = self.site_at(e);
        let mut flat_args = vec![
            Operand::Local(CTX),
            Operand::Local(SELF_HANDLE),
            Operand::Local(SELF_ID),
        ];
        let mut arg_locals = Vec::new();
        for a in args {
            for t in flat(a.ty) {
                let l = self.temp(t);
                self.emit(Inst::Set(l, Expr::Op(zero_of(t))));
                arg_locals.push(l);
            }
        }
        let m = self.temp(ValTy::I32);
        let is = self.rs_is(k);
        self.out.push(Vec::new());
        self.plain += 1;
        let mut vals = Vec::new();
        for a in args {
            vals.extend(self.expr(a));
        }
        self.plain -= 1;
        for (l, v) in arg_locals.iter().zip(vals) {
            self.emit(Inst::Set(*l, Expr::Op(v)));
        }
        self.emit(Inst::Set(m, Expr::Op(Operand::I32(0))));
        let fresh = self.out.pop().expect("the arguments");
        self.emit_if(is, vec![Inst::Set(m, Expr::Op(Operand::I32(1)))], fresh);
        flat_args.extend(arg_locals.iter().map(|l| Operand::Local(*l)));
        flat_args.push(Operand::Local(m));
        let mut results = vec![self.temp(ValTy::I32)];
        for t in flat(e.ty) {
            results.push(self.temp(t));
        }
        self.emit(Inst::Call {
            callee: Callee::Func(qualified.clone()),
            args: flat_args,
            results: results.clone(),
        });
        self.clear_rs();
        self.after_call(k, results[0]);
        results[1..].iter().map(|l| Operand::Local(*l)).collect()
    }

    fn site_match(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Match { scrutinee, arms } = &e.kind else {
            unreachable!("`site_match` lowers its own kind")
        };
        if arms
            .iter()
            .any(|a| a.guard.is_some() || !a.binds.is_empty() || matches!(a.pat, Pat::Bind(_)))
        {
            return self.site_match_tried(e);
        }
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let running = self.running();
        let sel = self.temp(ValTy::I32);
        self.out.push(Vec::new());
        self.plain += 1;
        let v = self.expr(scrutinee);
        self.plain -= 1;
        let optional = Self::optional_subject(scrutinee);
        let (chosen, rest) = self.match_subject_of(
            scrutinee.ty,
            v.clone(),
            arms,
            optional,
            self.failing_subject(scrutinee),
        );
        self.emit(Inst::Set(sel, Expr::Op(chosen)));
        let inside = self.inside(scrutinee, v);
        let values = Self::arm_values(scrutinee, &rest, &inside);
        // The names the arms give values to take them now; after a resume
        // inside an arm the frame gives them back.
        for arm in arms {
            self.match_binds(&arm.pat, &values);
        }
        let when_running = self.out.pop().expect("the scrutinee");
        // Resuming: the arm whose sites hold the one resumed.
        self.out.push(Vec::new());
        for arm in arms {
            let (a, b) = self.sites_in_block(&arm.stmts, arm.value.as_ref());
            let into = self.resuming_in(a, b);
            // What `sel` would have been for this arm to run: its case, the
            // status of a success, or what no case is (`else`).
            let case = match arm.pat {
                Pat::Case(c) | Pat::CaseOf { case: c, .. } => i32::from(c),
                Pat::Ok(_) => -1,
                Pat::Narrowed(_) => 0,
                Pat::None => NONE_ARM,
                Pat::Bind(_) | Pat::Else => -2,
            };
            self.emit_if(
                into,
                vec![Inst::Set(sel, Expr::Op(Operand::I32(case)))],
                vec![],
            );
        }
        let when_resuming = self.out.pop().expect("the resume");
        self.emit_if(running, when_running, when_resuming);
        let mut chain: Vec<Inst> = Vec::new();
        // Lower the arms in order (their sites are numbered in order), then
        // chain them from the last.
        let mut bodies = Vec::new();
        for arm in arms {
            self.out.push(Vec::new());
            self.open_block();
            for st in &arm.stmts {
                self.stmt(st);
            }
            if let Some(val) = &arm.value {
                let x = self.site_or_plain(val);
                for (o, x) in outs.iter().zip(x) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
            }
            self.close_block();
            bodies.push(self.out.pop().expect("the arm"));
        }
        for (arm, body) in arms.iter().zip(bodies).rev() {
            let want = match arm.pat {
                Pat::Case(c) | Pat::CaseOf { case: c, .. } => Some(i32::from(c)),
                Pat::Ok(_) => Some(-1),
                Pat::Narrowed(_) => Some(0),
                Pat::None => Some(NONE_ARM),
                Pat::Bind(_) | Pat::Else => None,
            };
            chain = match want {
                Some(c) => {
                    let t = self.temp(ValTy::I32);
                    vec![
                        Inst::Set(
                            t,
                            Expr::Bin(BinOp::Eq, ValTy::I32, Operand::Local(sel), Operand::I32(c)),
                        ),
                        Inst::If {
                            cond: Operand::Local(t),
                            then: body,
                            otherwise: chain,
                        },
                    ]
                }
                None => body,
            };
        }
        for i in chain {
            self.emit(i);
        }
        outs.into_iter().map(Operand::Local).collect()
    }

    /// A `match` whose arm waits, and whose arms are tried in order: one has a
    /// `where`, a nested pattern or takes any value [C18]. Running, each arm is
    /// tried while none is taken (its names set, then its test), as
    /// [`Self::match_guarded`] does, and the one taken is kept by its place; a
    /// resume takes the arm whose sites hold the one resumed, and reads no test
    /// again. (Before this, such a match took a guarded arm whenever its case
    /// matched: the guard was never read.)
    fn site_match_tried(&mut self, e: &TE) -> Vec<Operand> {
        let TK::Match { scrutinee, arms } = &e.kind else {
            unreachable!("`site_match_tried` lowers its own kind")
        };
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let running = self.running();
        let chosen = self.temp(ValTy::I32);
        self.out.push(Vec::new());
        self.plain += 1;
        let v = self.expr(scrutinee);
        let optional = Self::optional_subject(scrutinee);
        let (sel, rest) = self.match_subject_of(
            scrutinee.ty,
            v.clone(),
            arms,
            optional,
            self.failing_subject(scrutinee),
        );
        let inside = self.inside(scrutinee, v);
        let values = Self::arm_values(scrutinee, &rest, &inside);
        self.emit(Inst::Set(chosen, Expr::Op(Operand::I32(-1))));
        for (k, arm) in arms.iter().enumerate() {
            self.out.push(Vec::new());
            self.match_binds(&arm.pat, &values);
            for s in &arm.binds {
                self.stmt(s);
            }
            let holds = arm.guard.as_ref().map(|g| self.expr(g)[0].clone());
            let take = vec![Inst::Set(chosen, Expr::Op(Operand::I32(k as i32)))];
            match holds {
                Some(h) => self.emit_if(h, take, vec![]),
                None => self.emit_all(take),
            }
            let body = self.out.pop().expect("the arm's test");
            let tried = self.match_chain(&arm.pat, &sel, body, Vec::new(), optional);
            let open = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(chosen),
                    Operand::I32(-1),
                ),
            );
            self.emit_if(open, tried, vec![]);
        }
        self.plain -= 1;
        let when_running = self.out.pop().expect("the scrutinee");
        // Resuming: the arm whose sites hold the one resumed.
        self.out.push(Vec::new());
        for (k, arm) in arms.iter().enumerate() {
            let (a, b) = self.sites_in_block(&arm.stmts, arm.value.as_ref());
            let into = self.resuming_in(a, b);
            self.emit_if(
                into,
                vec![Inst::Set(chosen, Expr::Op(Operand::I32(k as i32)))],
                vec![],
            );
        }
        let when_resuming = self.out.pop().expect("the resume");
        self.emit_if(running, when_running, when_resuming);
        // The arms in order (their sites are numbered in order), then chained by
        // the one taken.
        let mut bodies = Vec::new();
        for arm in arms {
            self.out.push(Vec::new());
            self.open_block();
            for st in &arm.stmts {
                self.stmt(st);
            }
            if let Some(val) = &arm.value {
                let x = self.site_or_plain(val);
                for (o, x) in outs.iter().zip(x) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
            }
            self.close_block();
            bodies.push(self.out.pop().expect("the arm"));
        }
        let mut chain: Vec<Inst> = Vec::new();
        for (k, body) in bodies.into_iter().enumerate().rev() {
            let t = self.temp(ValTy::I32);
            chain = vec![
                Inst::Set(
                    t,
                    Expr::Bin(
                        BinOp::Eq,
                        ValTy::I32,
                        Operand::Local(chosen),
                        Operand::I32(k as i32),
                    ),
                ),
                Inst::If {
                    cond: Operand::Local(t),
                    then: body,
                    otherwise: chain,
                },
            ];
        }
        for i in chain {
            self.emit(i);
        }
        outs.into_iter().map(Operand::Local).collect()
    }

    fn site_or_plain(&mut self, e: &TE) -> Vec<Operand> {
        let (a, b) = self.sites_in(e.range);
        if a != b {
            self.site_expr(e)
        } else {
            let running = self.running();
            let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
            self.out.push(Vec::new());
            self.plain += 1;
            let v = self.expr(e);
            self.plain -= 1;
            for (o, x) in outs.iter().zip(v) {
                self.emit(Inst::Set(*o, Expr::Op(x)));
            }
            let then = self.out.pop().expect("the value");
            self.emit_if(running, then, vec![]);
            outs.into_iter().map(Operand::Local).collect()
        }
    }

    /// After a call that may have paused at site `k`: pause too (keeping this
    /// call's frame), or end with it when it was cancelled.
    fn after_call(&mut self, k: u32, status: Local) {
        let paused = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(status),
                Operand::I32(1),
            ),
        );
        self.out.push(Vec::new());
        self.suspend_at(k);
        let then = self.out.pop().expect("the pause");
        self.emit_if(paused, then, vec![]);
        let cancelled = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(status),
                Operand::I32(2),
            ),
        );
        self.out.push(Vec::new());
        self.run_all_defers();
        self.leave(2);
        let then = self.out.pop().expect("the cancel");
        self.emit_if(cancelled, then, vec![]);
    }

    /// Which arm of a race other than its call has happened, the first written one
    /// winning: a time arm whose tick has come, an `until` arm whose condition
    /// holds. Sets `win` when none has won yet.
    fn race_check(
        &mut self,
        arms: &[patina_sema::thir::RaceArm],
        key: u32,
        win: Local,
        now: Operand,
        resuming: bool,
    ) {
        self.plain += 1;
        for (i, a) in arms.iter().enumerate() {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            self.out.push(Vec::new());
            match &a.trigger {
                Trigger::Time(_) => {
                    let due = self
                        .res
                        .as_ref()
                        .and_then(|r| r.hidden.get(&Hidden::RaceDue(key, i as u32)).copied());
                    if let Some(d) = due {
                        let due = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::GeS, ValTy::I64, now.clone(), Operand::Local(d)),
                        );
                        self.emit_if(
                            due,
                            vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                            vec![],
                        );
                    }
                }
                Trigger::Until(c) => {
                    let x = self.expr(c);
                    self.emit_if(
                        x[0].clone(),
                        vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                        vec![],
                    );
                }
                Trigger::Call(_) => {}
                // An event has come only if this resume came of it: it is not
                // kept, so a race that starts has none [I4c].
                Trigger::Event(ev) if resuming => {
                    let on = self
                        .res
                        .as_ref()
                        .and_then(|r| r.hidden.get(&Hidden::RaceEventOn(key, i as u32)).copied());
                    let (it, _) = self.take_event(ev, on);
                    self.emit_if(
                        Operand::Local(it),
                        vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                        vec![],
                    );
                }
                Trigger::Event(_) => {}
            }
            let then = self.out.pop().expect("the arm check");
            self.emit_if(free, then, vec![]);
        }
        self.plain -= 1;
    }

    /// `wait first { … }`: the first arm to happen wins; a losing call is
    /// cancelled, so its `defer`s run [O4]. A call has happened only when it
    /// returns: an arm that already holds when the race starts wins before the call's
    /// first line runs, and costs no tick. Among arms that have happened, the first
    /// written wins.
    fn race(&mut self, e: &TE, arms: &[patina_sema::thir::RaceArm]) -> Vec<Operand> {
        // The arms' bodies are lowered from a small frame of their own: they nest.
        let (win, outs) = self.race_wait(e, arms);
        self.race_arms(arms, win, outs)
    }

    /// A race with a call written before another arm ([`patina_sema::thir::race_of_calls`])
    /// [O4], up to a winner (`win`) and the race's value. The calls start in written
    /// order; one that returns at once has happened, and the later ones don't start.
    /// Paused, each call's frames sit on the task's stack after the race's own (its
    /// place kept in `RaceCallPos`, its frames counted in `RaceCallFrames`), in the
    /// reverse of the order they paused in, which is the written order: a pass puts
    /// them in the written order, then handles each call in turn, resuming one that is
    /// due, keeping the frames of one that is not (`keep_next`), and resuming one that
    /// lost to an arm before it to be cancelled, so its `defer`s run. One that a later
    /// arm beats is resumed first when it is due, as it wins a tie; one that paused
    /// again, or was kept, and then lost is rewound (`rewind`) to be cancelled. So
    /// among the arms that happened in one pass, the first written wins.
    fn race_wait_calls(
        &mut self,
        e: &TE,
        arms: &[patina_sema::thir::RaceArm],
        calls: &[usize],
    ) -> (Local, Vec<Local>) {
        struct Slot {
            arm: usize,
            qualified: String,
            at: Local,
            every: Local,
            pos: Local,
            frames: Local,
            order: Local,
            results: Vec<Local>,
            zeros: Vec<Operand>,
        }
        let k = self.site_at(e);
        let key = e.range.start;
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let win = self.temp(ValTy::I32);
        self.emit(Inst::Set(win, Expr::Op(Operand::I32(-1))));
        let arm_sites: Vec<(u32, u32)> = arms
            .iter()
            .map(|a| self.sites_in_block(&a.stmts, a.value.as_ref()))
            .collect();
        let bodies_sites =
            arm_sites
                .iter()
                .filter(|(a, b)| a != b)
                .fold((0, 0), |all: (u32, u32), (a, b)| {
                    if all.0 == all.1 {
                        (*a, *b)
                    } else {
                        (all.0.min(*a), all.1.max(*b))
                    }
                });
        let hidden = |s: &Self, h: Hidden| {
            s.res
                .as_ref()
                .and_then(|r| r.hidden.get(&h).copied())
                .expect("a racing call's slots")
        };
        let mut slots: Vec<Slot> = Vec::new();
        for &a in calls {
            let Trigger::Call(c) = &arms[a].trigger else {
                continue;
            };
            let TK::Call {
                qualified, args, ..
            } = &c.kind
            else {
                continue;
            };
            let mut results = vec![self.temp(ValTy::I32)];
            for t in flat(c.ty) {
                results.push(self.temp(t));
            }
            let a32 = a as u32;
            slots.push(Slot {
                arm: a,
                qualified: qualified.clone(),
                at: hidden(self, Hidden::RaceCallAt(key, a32)),
                every: hidden(self, Hidden::RaceCallEvery(key, a32)),
                pos: hidden(self, Hidden::RaceCallPos(key, a32)),
                frames: hidden(self, Hidden::RaceCallFrames(key, a32)),
                order: self.temp(ValTy::I32),
                results,
                zeros: args.iter().flat_map(|x| flat(x.ty)).map(zero_of).collect(),
            });
        }
        let n = slots.len() as i64;
        let pcount = self.temp(ValTy::I32);
        // Call racing call `j`: mode 0 with its arguments, or 1 to resume it.
        let call = |s: &mut Self, slot: &Slot, mode: i32, args: Vec<Operand>| {
            let mut a = vec![
                Operand::Local(CTX),
                Operand::Local(SELF_HANDLE),
                Operand::Local(SELF_ID),
            ];
            a.extend(args);
            a.push(Operand::I32(mode));
            s.emit(Inst::Call {
                callee: Callee::Func(slot.qualified.clone()),
                args: a,
                results: slot.results.clone(),
            });
        };
        let rt = |s: &mut Self, name: &str, args: Vec<Operand>, results: Vec<Local>| {
            s.emit(Inst::Call {
                callee: Callee::Func(name.into()),
                args,
                results,
            });
        };
        // Whether call `j` was paused when the race last was.
        let paused = |s: &mut Self, slot: &Slot| {
            s.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::GeS,
                    ValTy::I64,
                    Operand::Local(slot.pos),
                    Operand::I64(0),
                ),
            )
        };
        let frames = |s: &mut Self, slot: &Slot| {
            s.set(
                ValTy::I32,
                Expr::Un(UnOp::Wrap, ValTy::I64, Operand::Local(slot.frames)),
            )
        };
        // Resume call `j` to be cancelled: it unwinds where it waits.
        let cancel = |s: &mut Self, slot: &Slot| {
            rt(s, task_rt::SET_CANCELLING, vec![Operand::I32(1)], vec![]);
            call(s, slot, 1, slot.zeros.clone());
            rt(s, task_rt::SET_CANCELLING, vec![Operand::I32(0)], vec![]);
        };
        // After calling `j` (frames pushed from `mark`): it returned, and won over any
        // arm after it; or it paused, and is counted in this pass's order.
        let after = |s: &mut Self, slot: &Slot, mark: Local| {
            let returned = s.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(slot.results[0])),
            );
            let mut won = Vec::new();
            if arms[slot.arm].value.is_none() {
                for (o, r) in outs.iter().zip(&slot.results[1..]) {
                    won.push(Inst::Set(*o, Expr::Op(Operand::Local(*r))));
                }
            }
            won.push(Inst::Set(win, Expr::Op(Operand::I32(slot.arm as i32))));
            s.out.push(Vec::new());
            let now_pushed = s.temp(ValTy::I32);
            rt(s, task_rt::PUSHED, vec![], vec![now_pushed]);
            let diff = s.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Sub,
                    ValTy::I32,
                    Operand::Local(now_pushed),
                    Operand::Local(mark),
                ),
            );
            s.emit(Inst::Set(
                slot.frames,
                Expr::Un(UnOp::ExtendS, ValTy::I32, diff),
            ));
            s.emit(Inst::Set(slot.order, Expr::Op(Operand::Local(pcount))));
            s.emit(Inst::Set(
                pcount,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    Operand::Local(pcount),
                    Operand::I32(1),
                ),
            ));
            let (a, ev) = (s.temp(ValTy::I64), s.temp(ValTy::I32));
            rt(s, task_rt::WAKE_GET, vec![], vec![a, ev]);
            s.emit(Inst::Set(slot.at, Expr::Op(Operand::Local(a))));
            s.emit(Inst::Set(slot.every, Expr::Op(Operand::Local(ev))));
            let paused = s.out.pop().expect("the pause");
            s.emit_if(returned.clone(), won, vec![]);
            let again = s.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, returned));
            s.emit_if(again, paused, vec![]);
        };
        // The calls that paused (or were kept) in this pass and then lost: last
        // first, each rewound and cancelled.
        let unwind = |s: &mut Self, slots: &[Slot]| {
            for o in (0..n).rev() {
                for slot in slots {
                    let is = s.set(
                        ValTy::I32,
                        Expr::Bin(
                            BinOp::Eq,
                            ValTy::I32,
                            Operand::Local(slot.order),
                            Operand::I32(o as i32),
                        ),
                    );
                    s.out.push(Vec::new());
                    let frames = frames(s, slot);
                    rt(s, task_rt::REWIND, vec![frames], vec![]);
                    cancel(s, slot);
                    let then = s.out.pop().expect("the unwind");
                    s.emit_if(is, then, vec![]);
                }
            }
        };
        // No winner: each paused call's place for the next pass, and the wake.
        let wait_again = |s: &mut Self, slots: &[Slot]| {
            for slot in slots {
                let kept = s.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::GeS,
                        ValTy::I32,
                        Operand::Local(slot.order),
                        Operand::I32(0),
                    ),
                );
                let last = s.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Sub,
                        ValTy::I32,
                        Operand::Local(pcount),
                        Operand::I32(1),
                    ),
                );
                let place = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Sub, ValTy::I32, last, Operand::Local(slot.order)),
                );
                s.emit(Inst::Set(slot.pos, Expr::Op(Operand::I64(-1))));
                s.emit_if(
                    kept,
                    vec![Inst::Set(
                        slot.pos,
                        Expr::Un(UnOp::ExtendS, ValTy::I32, place),
                    )],
                    vec![],
                );
            }
            let w = s.temp(ValTy::I64);
            s.emit(Inst::Set(w, Expr::Op(Operand::I64(-1))));
            let ev = s.temp(ValTy::I32);
            let untils = arms.iter().any(|a| matches!(a.trigger, Trigger::Until(_)));
            s.emit(Inst::Set(ev, Expr::Op(Operand::I32(i32::from(untils)))));
            let mut candidates: Vec<(Local, Option<Local>)> = Vec::new();
            for (i, a) in arms.iter().enumerate() {
                if let Trigger::Time(_) = a.trigger
                    && let Some(d) = s
                        .res
                        .as_ref()
                        .and_then(|r| r.hidden.get(&Hidden::RaceDue(key, i as u32)).copied())
                {
                    candidates.push((d, None));
                }
            }
            for slot in slots {
                candidates.push((slot.at, Some(slot.order)));
                // A paused call that waits on anything but time: every tick.
                let kept = s.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::GeS,
                        ValTy::I32,
                        Operand::Local(slot.order),
                        Operand::I32(0),
                    ),
                );
                let both = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::And, ValTy::I32, kept, Operand::Local(slot.every)),
                );
                s.emit(Inst::Set(
                    ev,
                    Expr::Bin(BinOp::Or, ValTy::I32, Operand::Local(ev), both),
                ));
            }
            for (c, gate) in candidates {
                let set = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I64, Operand::Local(c), Operand::I64(0)),
                );
                let set = match gate {
                    Some(order) => {
                        let kept = s.set(
                            ValTy::I32,
                            Expr::Bin(
                                BinOp::GeS,
                                ValTy::I32,
                                Operand::Local(order),
                                Operand::I32(0),
                            ),
                        );
                        s.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, set, kept))
                    }
                    None => set,
                };
                let none = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(w), Operand::I64(0)),
                );
                let less = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(c), Operand::Local(w)),
                );
                let better = s.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, none, less));
                let take = s.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, set, better));
                s.emit_if(
                    take,
                    vec![Inst::Set(w, Expr::Op(Operand::Local(c)))],
                    vec![],
                );
            }
            s.wake_set(Operand::Local(w), Operand::Local(ev));
            s.race_event_wake(arms, key);
            s.suspend_at(k);
        };

        let in_body = self.resuming_in(bodies_sites.0, bodies_sites.1);
        // Resuming inside an arm's body: that arm won earlier.
        self.out.push(Vec::new());
        for (i, (a, b)) in arm_sites.iter().enumerate() {
            let into = self.resuming_in(*a, *b);
            self.emit_if(
                into,
                vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                vec![],
            );
        }
        let pick = self.out.pop().expect("the pick");

        // The race itself.
        self.out.push(Vec::new());
        let is = self.rs_is(k);
        // -- resumed at the race --
        self.out.push(Vec::new());
        self.clear_rs();
        {
            // Cancelled: every paused call unwinds, in the order its frames sit,
            // then this call's defers.
            let c = self.temp(ValTy::I32);
            rt(self, task_rt::CANCELLING, vec![], vec![c]);
            self.out.push(Vec::new());
            for slot in slots.iter().rev() {
                let here = paused(self, slot);
                self.out.push(Vec::new());
                call(self, slot, 1, slot.zeros.clone());
                let then = self.out.pop().expect("the unwind");
                self.emit_if(here, then, vec![]);
            }
            self.run_all_defers();
            self.leave(2);
            let then = self.out.pop().expect("the cancel");
            self.emit_if(Operand::Local(c), then, vec![]);
        }
        let now = self.now();
        self.race_check(arms, key, win, now.clone(), true);
        self.emit(Inst::Set(pcount, Expr::Op(Operand::I32(0))));
        for slot in &slots {
            self.emit(Inst::Set(slot.order, Expr::Op(Operand::I32(-1))));
        }
        // The paused calls' frames put in the order the calls are written, the last
        // written's first as they sit: each call's kept, then all of them rewound.
        let all = self.temp(ValTy::I32);
        self.emit(Inst::Set(all, Expr::Op(Operand::I32(0))));
        for slot in slots.iter().rev() {
            let here = paused(self, slot);
            self.out.push(Vec::new());
            let its = frames(self, slot);
            rt(self, task_rt::KEEP_NEXT, vec![its.clone()], vec![]);
            self.emit(Inst::Set(
                all,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(all), its),
            ));
            let then = self.out.pop().expect("the keep");
            self.emit_if(here, then, vec![]);
        }
        rt(self, task_rt::REWIND, vec![Operand::Local(all)], vec![]);
        for slot in &slots {
            let here = paused(self, slot);
            self.out.push(Vec::new());
            {
                // An arm before it won.
                let some = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
                );
                let before = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::LtS,
                        ValTy::I32,
                        Operand::Local(win),
                        Operand::I32(slot.arm as i32),
                    ),
                );
                let lost = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, some, before));
                self.out.push(Vec::new());
                cancel(self, slot);
                let lose = self.out.pop().expect("the loss");
                // Due: its time has come, or it waits on more than time.
                self.out.push(Vec::new());
                let set = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::GeS,
                        ValTy::I64,
                        Operand::Local(slot.at),
                        Operand::I64(0),
                    ),
                );
                let come = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I64, now.clone(), Operand::Local(slot.at)),
                );
                let timed = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, set, come));
                let due = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Or, ValTy::I32, timed, Operand::Local(slot.every)),
                );
                // A call paused with no time and not every tick waits on a
                // signal (another mod's call that waits, `call-waiting`): the
                // signal wakes the task, not the call, so the call is resumed
                // whenever the race is, and takes its answer or pauses again
                // [X4, M3; lists-seams S5].
                let untimed = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::LtS,
                        ValTy::I64,
                        Operand::Local(slot.at),
                        Operand::I64(0),
                    ),
                );
                let due = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, due, untimed));
                self.out.push(Vec::new());
                let mark = self.temp(ValTy::I32);
                rt(self, task_rt::PUSHED, vec![], vec![mark]);
                call(self, slot, 1, slot.zeros.clone());
                after(self, slot, mark);
                let resume = self.out.pop().expect("the resume");
                self.out.push(Vec::new());
                let frames = frames(self, slot);
                rt(self, task_rt::KEEP_NEXT, vec![frames], vec![]);
                self.emit(Inst::Set(slot.order, Expr::Op(Operand::Local(pcount))));
                self.emit(Inst::Set(
                    pcount,
                    Expr::Bin(
                        BinOp::Add,
                        ValTy::I32,
                        Operand::Local(pcount),
                        Operand::I32(1),
                    ),
                ));
                let keep = self.out.pop().expect("the keep");
                self.emit_if(due, resume, keep);
                let go_on = self.out.pop().expect("the pass");
                self.emit_if(lost, lose, go_on);
            }
            let then = self.out.pop().expect("the place");
            self.emit_if(here, then, vec![]);
        }
        let won = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        unwind(self, &slots);
        let then = self.out.pop().expect("the unwind");
        self.out.push(Vec::new());
        wait_again(self, &slots);
        let otherwise = self.out.pop().expect("the wait");
        self.emit_if(won, then, otherwise);
        let resumed = self.out.pop().expect("the resumed race");

        // -- a fresh race --
        self.out.push(Vec::new());
        self.plain += 1;
        for (i, a) in arms.iter().enumerate() {
            if let Trigger::Time(x) = &a.trigger
                && let Some(d) = self
                    .res
                    .as_ref()
                    .and_then(|r| r.hidden.get(&Hidden::RaceDue(key, i as u32)).copied())
            {
                let secs = self.expr(x);
                let due = self.due_in(secs[0].clone());
                self.emit(Inst::Set(d, Expr::Op(due)));
            }
        }
        self.plain -= 1;
        self.race_event_starts(arms, key);
        // An arm that holds already wins now; no call is started.
        let now = self.now();
        self.race_check(arms, key, win, now, false);
        self.emit(Inst::Set(pcount, Expr::Op(Operand::I32(0))));
        for slot in &slots {
            self.emit(Inst::Set(slot.order, Expr::Op(Operand::I32(-1))));
            self.emit(Inst::Set(slot.pos, Expr::Op(Operand::I64(-1))));
        }
        for slot in &slots {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            self.out.push(Vec::new());
            self.plain += 1;
            let mut args = Vec::new();
            if let Trigger::Call(c) = &arms[slot.arm].trigger
                && let TK::Call { args: xs, .. } = &c.kind
            {
                for x in xs {
                    args.extend(self.expr(x));
                }
            }
            self.plain -= 1;
            let mark = self.temp(ValTy::I32);
            rt(self, task_rt::PUSHED, vec![], vec![mark]);
            call(self, slot, 0, args);
            after(self, slot, mark);
            let started = self.out.pop().expect("the start");
            self.emit_if(free, started, vec![]);
        }
        let won = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::GeS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        unwind(self, &slots);
        let then = self.out.pop().expect("the unwind");
        self.out.push(Vec::new());
        wait_again(self, &slots);
        let otherwise = self.out.pop().expect("the wait");
        self.emit_if(won, then, otherwise);
        let fresh = self.out.pop().expect("the fresh race");
        self.emit_if(is, resumed, fresh);
        self.race_events_clear(arms);
        let race = self.out.pop().expect("the race");
        self.emit_if(in_body, pick, race);
        (win, outs)
    }

    /// The race itself, up to a winner: which arm won (`win`), and the slots of the
    /// race's value.
    fn race_wait(&mut self, e: &TE, arms: &[patina_sema::thir::RaceArm]) -> (Local, Vec<Local>) {
        let calls: Vec<usize> = arms
            .iter()
            .enumerate()
            .filter(|(_, a)| matches!(a.trigger, Trigger::Call(_)))
            .map(|(i, _)| i)
            .collect();
        if patina_sema::thir::race_of_calls(arms) {
            return self.race_wait_calls(e, arms, &calls);
        }
        let k = self.site_at(e);
        // The race's own values are named by the race, as the analysis names them.
        let key = e.range.start;
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let win = self.temp(ValTy::I32);
        self.emit(Inst::Set(win, Expr::Op(Operand::I32(-1))));
        // The sites in each arm's body, and in all of them.
        let arm_sites: Vec<(u32, u32)> = arms
            .iter()
            .map(|a| self.sites_in_block(&a.stmts, a.value.as_ref()))
            .collect();
        let bodies_sites =
            arm_sites
                .iter()
                .filter(|(a, b)| a != b)
                .fold((0, 0), |all: (u32, u32), (a, b)| {
                    if all.0 == all.1 {
                        (*a, *b)
                    } else {
                        (all.0.min(*a), all.1.max(*b))
                    }
                });
        let hidden = |s: &Self, h: Hidden| s.res.as_ref().and_then(|r| r.hidden.get(&h).copied());
        let call_arm = arms
            .iter()
            .position(|a| matches!(a.trigger, Trigger::Call(_)));
        let (at, every) = (
            hidden(self, Hidden::RaceAt(key)),
            hidden(self, Hidden::RaceEvery(key)),
        );
        let call_results: Vec<Local> = match call_arm.map(|i| &arms[i].trigger) {
            Some(Trigger::Call(c)) => {
                let mut r = vec![self.temp(ValTy::I32)];
                for t in flat(c.ty) {
                    r.push(self.temp(t));
                }
                r
            }
            _ => vec![],
        };
        // Call the racing function: mode 0 with its arguments, or 1 to resume it.
        let call = |s: &mut Self, mode: i32, args: Vec<Operand>| {
            if let Some(Trigger::Call(c)) = call_arm.map(|i| &arms[i].trigger)
                && let TK::Call { qualified, .. } = &c.kind
            {
                let mut a = vec![
                    Operand::Local(CTX),
                    Operand::Local(SELF_HANDLE),
                    Operand::Local(SELF_ID),
                ];
                a.extend(args);
                a.push(Operand::I32(mode));
                s.emit(Inst::Call {
                    callee: Callee::Func(qualified.clone()),
                    args: a,
                    results: call_results.clone(),
                });
            }
        };
        let call_arg_tys: Vec<ValTy> = match call_arm.map(|i| &arms[i].trigger) {
            Some(Trigger::Call(c)) => match &c.kind {
                TK::Call { args, .. } => args.iter().flat_map(|a| flat(a.ty)).collect(),
                _ => vec![],
            },
            _ => vec![],
        };
        // The racing call's own wake, kept to know when it is due.
        let keep_wake = |s: &mut Self| {
            if let (Some(at), Some(every)) = (at, every) {
                let (a, ev) = (s.temp(ValTy::I64), s.temp(ValTy::I32));
                s.emit(Inst::Call {
                    callee: Callee::Func(task_rt::WAKE_GET.into()),
                    args: vec![],
                    results: vec![a, ev],
                });
                s.emit(Inst::Set(at, Expr::Op(Operand::Local(a))));
                s.emit(Inst::Set(every, Expr::Op(Operand::Local(ev))));
            }
        };
        // The wake for the whole race: the earliest time arm, the call's, and every
        // tick if an `until` arm is waiting.
        let set_wake = |s: &mut Self| {
            let w = s.temp(ValTy::I64);
            s.emit(Inst::Set(w, Expr::Op(Operand::I64(-1))));
            let ev = s.temp(ValTy::I32);
            let untils = arms.iter().any(|a| matches!(a.trigger, Trigger::Until(_)));
            s.emit(Inst::Set(ev, Expr::Op(Operand::I32(i32::from(untils)))));
            let mut candidates = Vec::new();
            for (i, a) in arms.iter().enumerate() {
                if let Trigger::Time(_) = a.trigger
                    && let Some(d) = hidden(s, Hidden::RaceDue(key, i as u32))
                {
                    candidates.push(d);
                }
            }
            if let Some(at) = at {
                candidates.push(at);
            }
            for c in candidates {
                // w = min over the ones that are set (>= 0)
                let set = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I64, Operand::Local(c), Operand::I64(0)),
                );
                let none = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(w), Operand::I64(0)),
                );
                let less = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(c), Operand::Local(w)),
                );
                let better = s.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, none, less));
                let take = s.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, set, better));
                s.emit_if(
                    take,
                    vec![Inst::Set(w, Expr::Op(Operand::Local(c)))],
                    vec![],
                );
            }
            if let Some(every) = every {
                s.emit(Inst::Set(
                    ev,
                    Expr::Bin(
                        BinOp::Or,
                        ValTy::I32,
                        Operand::Local(ev),
                        Operand::Local(every),
                    ),
                ));
            }
            s.wake_set(Operand::Local(w), Operand::Local(ev));
            s.race_event_wake(arms, key);
        };

        let in_body = self.resuming_in(bodies_sites.0, bodies_sites.1);
        // Resuming inside an arm's body: that arm won earlier.
        self.out.push(Vec::new());
        for (i, (a, b)) in arm_sites.iter().enumerate() {
            let into = self.resuming_in(*a, *b);
            self.emit_if(
                into,
                vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                vec![],
            );
        }
        let pick = self.out.pop().expect("the pick");

        // The race itself.
        self.out.push(Vec::new());
        let is = self.rs_is(k);
        // -- resumed at the race --
        self.out.push(Vec::new());
        self.clear_rs();
        {
            // Cancelled: a racing call unwinds first, then this call's defers.
            let c = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::CANCELLING.into()),
                args: vec![],
                results: vec![c],
            });
            self.out.push(Vec::new());
            if call_arm.is_some() {
                let zeros: Vec<Operand> = call_arg_tys.iter().map(|t| zero_of(*t)).collect();
                call(self, 1, zeros);
            }
            self.run_all_defers();
            self.leave(2);
            let then = self.out.pop().expect("the cancel");
            self.emit_if(Operand::Local(c), then, vec![]);
        }
        let now = self.now();
        self.race_check(arms, key, win, now.clone(), true);
        if let (Some(ci), Some(at), Some(every)) = (call_arm, at, every) {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            // Another arm won: the call is cancelled where it waits.
            self.out.push(Vec::new());
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::SET_CANCELLING.into()),
                args: vec![Operand::I32(1)],
                results: vec![],
            });
            let zeros: Vec<Operand> = call_arg_tys.iter().map(|t| zero_of(*t)).collect();
            call(self, 1, zeros.clone());
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::SET_CANCELLING.into()),
                args: vec![Operand::I32(0)],
                results: vec![],
            });
            let lost = self.out.pop().expect("the loss");
            // Nothing else won: resume the call if its wait is due, else keep it.
            self.out.push(Vec::new());
            let due_set = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::GeS, ValTy::I64, Operand::Local(at), Operand::I64(0)),
            );
            let due_now = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::GeS, ValTy::I64, now.clone(), Operand::Local(at)),
            );
            let timed = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::And, ValTy::I32, due_set, due_now),
            );
            let due = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Or, ValTy::I32, timed, Operand::Local(every)),
            );
            // A call paused with no time and not every tick waits on a signal
            // (another mod's call that waits, `call-waiting`): the signal wakes the
            // task, not the call, so the call is resumed whenever the race is, and
            // takes its answer or pauses on it again [X4, M3; lists-seams S5].
            let untimed = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(at), Operand::I64(0)),
            );
            let due = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, due, untimed));
            self.out.push(Vec::new());
            call(self, 1, zeros);
            let returned = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(call_results[0])),
            );
            let mut keep = Vec::new();
            for (o, r) in outs.iter().zip(&call_results[1..]) {
                keep.push(Inst::Set(*o, Expr::Op(Operand::Local(*r))));
            }
            keep.push(Inst::Set(win, Expr::Op(Operand::I32(ci as i32))));
            self.out.push(Vec::new());
            keep_wake(self);
            let rewait = self.out.pop().expect("the wake");
            self.emit_if(
                returned,
                if arms[ci].value.is_some() {
                    vec![Inst::Set(win, Expr::Op(Operand::I32(ci as i32)))]
                } else {
                    keep
                },
                rewait,
            );
            let resume_call = self.out.pop().expect("the resume");
            self.emit_if(
                due,
                resume_call,
                vec![Inst::Call {
                    callee: Callee::Func(task_rt::KEEP_INNER.into()),
                    args: vec![],
                    results: vec![],
                }],
            );
            let waiting = self.out.pop().expect("the call");
            self.emit_if(free, waiting, lost);
        }
        // Still nobody: wait again.
        let none_won = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        set_wake(self);
        self.suspend_at(k);
        let again = self.out.pop().expect("the wait");
        self.emit_if(none_won, again, vec![]);
        let resumed = self.out.pop().expect("the resumed race");

        // -- a fresh race --
        self.out.push(Vec::new());
        self.plain += 1;
        for (i, a) in arms.iter().enumerate() {
            if let Trigger::Time(x) = &a.trigger
                && let Some(d) = hidden(self, Hidden::RaceDue(key, i as u32))
            {
                let secs = self.expr(x);
                let due = self.due_in(secs[0].clone());
                self.emit(Inst::Set(d, Expr::Op(due)));
            }
        }
        self.plain -= 1;
        self.race_event_starts(arms, key);
        // An arm that holds already wins now; the call is not started.
        let now = self.now();
        self.race_check(arms, key, win, now, false);
        if let Some(ci) = call_arm {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            self.out.push(Vec::new());
            self.plain += 1;
            let mut call_args = Vec::new();
            if let Some(Trigger::Call(c)) = call_arm.map(|i| &arms[i].trigger)
                && let TK::Call { args, .. } = &c.kind
            {
                for a in args {
                    call_args.extend(self.expr(a));
                }
            }
            self.plain -= 1;
            call(self, 0, call_args);
            let returned = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(call_results[0])),
            );
            let mut keep = Vec::new();
            for (o, r) in outs.iter().zip(&call_results[1..]) {
                keep.push(Inst::Set(*o, Expr::Op(Operand::Local(*r))));
            }
            keep.push(Inst::Set(win, Expr::Op(Operand::I32(ci as i32))));
            self.out.push(Vec::new());
            keep_wake(self);
            let rewait = self.out.pop().expect("the wake");
            self.emit_if(
                returned,
                if arms[ci].value.is_some() {
                    vec![Inst::Set(win, Expr::Op(Operand::I32(ci as i32)))]
                } else {
                    keep
                },
                rewait,
            );
            let started = self.out.pop().expect("the call");
            self.emit_if(free, started, vec![]);
        }
        let none_won = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        set_wake(self);
        self.suspend_at(k);
        let wait = self.out.pop().expect("the wait");
        self.emit_if(none_won, wait, vec![]);
        let fresh = self.out.pop().expect("the fresh race");
        self.emit_if(is, resumed, fresh);
        self.race_events_clear(arms);
        let race = self.out.pop().expect("the race");
        self.emit_if(in_body, pick, race);
        (win, outs)
    }

    /// The winner's arm (its sites follow the race's).
    fn race_arms(
        &mut self,
        arms: &[patina_sema::thir::RaceArm],
        win: Local,
        outs: Vec<Local>,
    ) -> Vec<Operand> {
        let mut bodies = Vec::new();
        for a in arms {
            self.out.push(Vec::new());
            self.open_block();
            for st in &a.stmts {
                self.stmt(st);
            }
            if let Some(v) = &a.value {
                let x = self.site_or_plain(v);
                for (o, x) in outs.iter().zip(x) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
            }
            self.close_block();
            bodies.push(self.out.pop().expect("the arm"));
        }
        for (i, body) in bodies.into_iter().enumerate() {
            let is = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(win),
                    Operand::I32(i as i32),
                ),
            );
            self.emit_if(is, body, vec![]);
        }
        outs.into_iter().map(Operand::Local).collect()
    }

    /// `"{n} left"`: the pieces, laid end to end in a new buffer; text for each reader
    /// is its message ([`Self::text_interp`]). Out of line, so [`Self::expr`]'s frame
    /// is what it was (call K).
    #[inline(never)]
    fn interp(&mut self, parts: &[InterpPart], e: &TE) -> Vec<Operand> {
        if e.ty == Ty::Text && self.names.text.is_some() {
            return self.text_interp(parts, e.range);
        }
        let mut pieces: Vec<(Operand, Operand)> = Vec::new();
        for p in parts {
            match p {
                InterpPart::Lit(s) => pieces.push(self.words(s)),
                InterpPart::Value(x) => {
                    let v = self.expr(x);
                    match x.ty {
                        Ty::Int => pieces.push(self.int_text(v[0].clone())),
                        _ if v.len() == 2 => pieces.push((v[0].clone(), v[1].clone())),
                        _ => {}
                    }
                }
            }
        }
        self.text_of(pieces)
    }

    /// `"{n} left"` for each reader [C11; screens-text-1]: the template's message,
    /// its key and each value as an argument of its kind, written in a new buffer
    /// in the host's wire form.
    /// A text literal for each reader [C11; screens-text-1]: its message, out of line
    /// (call K).
    #[inline(never)]
    fn text_literal(&mut self, s: &str, at: TextRange) -> Vec<Operand> {
        let form = self
            .names
            .text
            .clone()
            .expect("text is made for each reader");
        let t = crate::text::Template::words(s);
        let bytes = crate::text::literal(&form, &t);
        if !t.is_empty() {
            let line = self.pos(at).line;
            self.texts.push((t.key(&form.prefix), t.fluent(), line));
        }
        let n = bytes.len() as i32;
        let d = self.data(bytes);
        vec![Operand::Data(d), Operand::I32(n)]
    }

    #[inline(never)]
    fn text_interp(&mut self, parts: &[InterpPart], at: TextRange) -> Vec<Operand> {
        use crate::text::{ArgKind, Template, VARINT, ZIGZAG, arg_head, head, name_of};
        let form = self
            .names
            .text
            .clone()
            .expect("text is made for each reader");
        let locals = &self.body.locals;
        let ci = self.body.unit_index as usize;
        let vars = self.names.vars.get(ci);
        let settings = self.names.settings.get(ci);
        let members = &self.names.member_names;
        let namer = crate::text::Namer {
            local: &|id| locals.get(id as usize).map(|l| l.name.clone()),
            var: &|i| vars.and_then(|v| v.get(i).cloned()),
            setting: &|i| settings.and_then(|v| v.get(i).cloned()),
            member: &|b| members.get(&b).cloned(),
        };
        let t = Template::of(parts, |x| name_of(x, &namer));
        let key = t.key(&form.prefix);
        let line = self.pos(at).line;
        self.texts.push((key.clone(), t.fluent(), line));
        let names: Vec<String> = t.names().into_iter().map(str::to_string).collect();
        let mut values: Vec<(ArgKind, Vec<Operand>)> = Vec::new();
        for p in parts {
            if let InterpPart::Value(x) = p {
                let v = self.expr(x);
                values.push((ArgKind::of(x.ty, &form).unwrap_or(ArgKind::Str), v));
            }
        }
        // What is fixed is data; what isn't is written after it, the buffer as long
        // as the most it can take.
        let head = head(&key, values.len());
        let heads: Vec<Vec<u8>> = names
            .iter()
            .zip(&values)
            .map(|(n, (k, _))| arg_head(n, k.case(&form.cases)))
            .collect();
        let fixed: usize = head.len() + heads.iter().map(Vec::len).sum::<usize>();
        let size = self.temp(ValTy::I32);
        self.emit(Inst::Set(size, Expr::Op(Operand::I32(fixed as i32))));
        for (k, v) in &values {
            let more = match k {
                ArgKind::Int | ArgKind::Timestamp | ArgKind::Duration => Operand::I32(10),
                ArgKind::Float => Operand::I32(8),
                ArgKind::Str | ArgKind::Action => self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Add, ValTy::I32, v[1].clone(), Operand::I32(5)),
                ),
                ArgKind::Text => v[1].clone(),
            };
            self.emit(Inst::Set(
                size,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(size), more),
            ));
        }
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::Local(size), Operand::I32(1)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        let put = |lw: &mut Self, bytes: Vec<u8>| {
            let n = bytes.len() as i32;
            let d = lw.data(bytes);
            lw.emit(Inst::Copy {
                dst: Operand::Local(p),
                src: Operand::Data(d),
                len: Operand::I32(n),
            });
            lw.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(n)),
            ));
        };
        let call = |lw: &mut Self, f: &str, v: Operand| {
            lw.emit(Inst::Call {
                callee: Callee::Func(f.into()),
                args: vec![Operand::Local(p), v],
                results: vec![p],
            });
        };
        put(self, head);
        for (h, (k, v)) in heads.into_iter().zip(values) {
            put(self, h);
            match k {
                ArgKind::Int | ArgKind::Timestamp => call(self, ZIGZAG, v[0].clone()),
                // A time is seconds: the host's span is whole milliseconds, none
                // below nothing.
                ArgKind::Duration => {
                    let ms = self.set(
                        ValTy::F64,
                        Expr::Bin(
                            BinOp::Mul,
                            ValTy::F64,
                            v[0].clone(),
                            Operand::F64(1000f64.to_bits()),
                        ),
                    );
                    let whole = self.set(ValTy::I64, Expr::Un(UnOp::F64ToI64, ValTy::F64, ms));
                    let neg = self.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::LtS, ValTy::I64, whole.clone(), Operand::I64(0)),
                    );
                    let n = self.temp(ValTy::I64);
                    self.emit(Inst::Set(n, Expr::Op(whole)));
                    self.emit_if(neg, vec![Inst::Set(n, Expr::Op(Operand::I64(0)))], vec![]);
                    call(self, VARINT, Operand::Local(n));
                }
                ArgKind::Float => {
                    self.emit(Inst::Store {
                        ty: MemTy::F64,
                        addr: Operand::Local(p),
                        offset: 0,
                        value: v[0].clone(),
                    });
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
                    ));
                }
                ArgKind::Str | ArgKind::Action | ArgKind::Text => {
                    if k != ArgKind::Text {
                        let len = self.set(
                            ValTy::I64,
                            Expr::Un(UnOp::ExtendU, ValTy::I32, v[1].clone()),
                        );
                        call(self, VARINT, len);
                    }
                    self.emit(Inst::Copy {
                        dst: Operand::Local(p),
                        src: v[0].clone(),
                        len: v[1].clone(),
                    });
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), v[1].clone()),
                    ));
                }
            }
        }
        let len = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Local(p),
                Operand::Local(buf),
            ),
        );
        vec![Operand::Local(buf), len]
    }

    /// Words as a piece of text.
    fn words(&mut self, s: &str) -> (Operand, Operand) {
        let d = self.data(s.as_bytes().to_vec());
        (Operand::Data(d), Operand::I32(s.len() as i32))
    }

    /// An int written out, as a piece of text.
    fn int_text(&mut self, v: Operand) -> (Operand, Operand) {
        let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::INT_TO_STR.into()),
            args: vec![v],
            results: vec![ptr, len],
        });
        (Operand::Local(ptr), Operand::Local(len))
    }

    /// Pieces of text, one after another in a text of their own.
    fn text_of(&mut self, pieces: Vec<(Operand, Operand)>) -> Vec<Operand> {
        let total = self.temp(ValTy::I32);
        self.emit(Inst::Set(total, Expr::Op(Operand::I32(0))));
        for (_, len) in &pieces {
            self.emit(Inst::Set(
                total,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(total), len.clone()),
            ));
        }
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::Local(total), Operand::I32(1)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        for (ptr, len) in pieces {
            self.emit(Inst::Copy {
                dst: Operand::Local(p),
                src: ptr,
                len: len.clone(),
            });
            self.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), len),
            ));
        }
        vec![Operand::Local(buf), Operand::Local(total)]
    }
}

/// How a value crosses a frame.
#[derive(Clone, Copy)]
enum Piece {
    /// An entity's handle: not kept. The lasting id that follows it finds the
    /// entity again when the frame is read ([`task_rt::AGAIN`]).
    Handle,
    /// A player (five values): the two halves of their id are kept, and where
    /// they are connected, their body and its lasting id are found again when the
    /// frame is read ([`task_rt::NARROWED_AGAIN`]).
    Player,
    /// A zigzag varint of an `i64`.
    Long,
    /// A zigzag varint of an `i32`.
    Int,
    Float,
    /// A length and the bytes.
    Str,
    /// A list: its count, then each item [lang-core-2].
    List(Ty),
    /// A map: its count, then each entry [A5; lang-core-2].
    Map(Ty, Ty),
}

/// A map's row as the record it is: its key (an enum's case as a whole int, as the
/// row keeps it) and its value, eight bytes a flat value, `map_stride` apart
/// [A5; lang-core-2].
fn map_row_ty(key: Ty, value: Ty) -> Ty {
    let key = match key {
        Ty::Enum(_) => Ty::Int,
        other => other,
    };
    Ty::strukt(patina_sema::ty::StructTy {
        name: String::new(),
        fields: vec![("key".into(), key), ("value".into(), value)],
        unique: false,
        host: false,
    })
}

const VARINT_WRITE: &str = "patina.pc.varint_write";
const VARINT_READ: &str = "patina.pc.varint_read";

impl crate::Module {
    /// Take a lowered function, renumbering its data segments and fault sites into the
    /// module's, and recording its cost label.
    pub fn add_lowered(&mut self, lowered: &Lowered) -> u32 {
        let data: Vec<DataId> = lowered.data.iter().map(|d| self.data(d.clone())).collect();
        let sites: Vec<u32> = lowered.sites.iter().map(|p| self.site(*p)).collect();
        let mut f = lowered.function.clone();
        renumber(&mut f.body, &data, &sites);
        self.functions.push(f);
        self.label(lowered.label.0.clone(), lowered.label.1)
    }
}

/// Renumber a function's data segments and fault sites into its module's. Only
/// the kinds that hold lists are walked here, so a level of nesting costs this small
/// frame (call K: generated code nests as deep as its source).
fn renumber(body: &mut [Inst], data: &[DataId], sites: &[u32]) {
    for i in body {
        match i {
            Inst::Block(b) | Inst::Loop(b) => renumber(b, data, sites),
            Inst::If {
                cond,
                then,
                otherwise,
            } => {
                renumber_operand(cond, data);
                renumber(then, data, sites);
                renumber(otherwise, data, sites);
            }
            flat => renumber_flat(flat, data, sites),
        }
    }
}

fn renumber_operand(o: &mut Operand, data: &[DataId]) {
    if let Operand::Data(d) = o {
        *d = data[d.0 as usize];
    }
}

/// [`renumber`] for one instruction that holds no list.
fn renumber_flat(i: &mut Inst, data: &[DataId], sites: &[u32]) {
    let fix = |o: &mut Operand| renumber_operand(o, data);
    let fix_expr = |e: &mut Expr| match e {
        Expr::Op(o) | Expr::Un(_, _, o) | Expr::MemoryGrow(o) => fix(o),
        Expr::Bin(_, _, a, b) => {
            fix(a);
            fix(b);
        }
        Expr::Load { addr, .. } => fix(addr),
        Expr::MemorySize => {}
    };
    match i {
        Inst::Set(_, e) => fix_expr(e),
        Inst::SetGlobal(_, o) | Inst::BrIf(o, _) => fix(o),
        Inst::Store { addr, value, .. } => {
            fix(addr);
            fix(value);
        }
        Inst::Copy { dst, src, len } => {
            fix(dst);
            fix(src);
            fix(len);
        }
        Inst::Zero { dst, len } => {
            fix(dst);
            fix(len);
        }
        Inst::Call { args, .. }
        | Inst::HostCall { args, .. }
        | Inst::Conserved { args, .. }
        | Inst::HostOp { args, .. }
        | Inst::Return(args) => args.iter_mut().for_each(fix),
        Inst::Emit { subject, args, .. } => {
            fix(subject);
            args.iter_mut().for_each(fix);
        }
        Inst::RunEnd { ok } => fix(ok),
        Inst::Fault {
            site,
            subject,
            text,
            ..
        } => {
            *site = sites[*site as usize];
            if let Some(s) = subject {
                fix(s);
            }
            if let Some(t) = text {
                t.iter_mut().for_each(fix);
            }
        }
        Inst::RunBegin | Inst::Br(_) | Inst::Trap | Inst::Pos(_) => {}
        // The kinds that hold lists: `renumber` takes them.
        Inst::Block(_) | Inst::Loop(_) | Inst::If { .. } => {}
    }
}

/// The lowerer lends itself to a host's inline code ([`crate::inline`]).
impl crate::inline::Builder for Lw<'_> {
    fn set(&mut self, ty: ValTy, e: Expr) -> Operand {
        Lw::set(self, ty, e)
    }
}
