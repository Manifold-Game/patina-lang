//! PIR, the Patina IR (docs/compiler-architecture.md, "The IR: PIR").
//!
//! A structured, typed IR over machine values. Functions are trees of blocks (`Block`,
//! `Loop`, `If`, `Br`, `Return`) over numbered local slots, with three-address
//! instructions inside, so it maps one to one onto WebAssembly. Language values wider
//! than one machine value (a string, an entity, a player) are flattened into several
//! slots when bodies are lowered.
//!
//! Two kinds of instruction live here. **Machine** instructions (`Set`, `Store`, `Call`,
//! `Br`…) are what the wasm backend translates. **Host** instructions (`HostCall`,
//! `Fault`) say what the language means without saying how a host does it; a host
//! backend rewrites them into machine instructions before code generation, so the wasm
//! backend never knows a host.

pub mod build;
pub mod frame;
pub mod lists;
pub mod lower;
pub mod maps;
pub mod maths;
pub mod opt;
pub mod print;
pub mod runtime;
pub mod strings;
pub mod suspend;
pub mod text;
pub mod verify;

use patina_host::BindingId;

/// A machine value type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValTy {
    I32,
    I64,
    F64,
    /// Only as a host call's argument (a canonical ABI `f32`).
    F32,
}

/// A local slot of a function; parameters come first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Local(pub u32);

/// A constant data segment of the module (string literals, constant payloads).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DataId(pub u32);

/// A mutable global of the module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlobalId(pub u32);

/// A function to call: one of the module's own, or an import, by name. Names are
/// resolved to indices when the module is assembled, so a function body can be
/// generated (and cached) before the module's layout is known.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Callee {
    Func(String),
    Import { module: String, name: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Operand {
    Local(Local),
    I32(i32),
    I64(i64),
    /// An `f64` constant, as its bits.
    F64(u64),
    /// An `f32` constant, as its bits.
    F32(u32),
    /// The address of a data segment (an `i32`), fixed when the module is laid out.
    Data(DataId),
    Global(GlobalId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    /// Signed division, truncating (the wasm instruction; the language's `div` rounds
    /// down and is lowered onto this).
    DivS,
    RemS,
    DivU,
    RemU,
    And,
    Or,
    Xor,
    Shl,
    ShrS,
    ShrU,
    Eq,
    Ne,
    LtS,
    LeS,
    GtS,
    GeS,
    LtU,
    GeU,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    /// `x == 0`, giving an `i32`.
    Eqz,
    /// `i64` to `i32`, keeping the low bits.
    Wrap,
    /// `i32` to `i64`, unsigned.
    ExtendU,
    /// `i32` to `i64`, signed.
    ExtendS,
    /// `-x` of an `f64`.
    FNeg,
    /// `|x|` of an `f64`.
    FAbs,
    /// An `f64` rounded down, to an `f64`.
    FFloor,
    /// An `f64` rounded up, to an `f64`.
    FCeil,
    /// The square root of an `f64` (exact to the last bit on every machine).
    FSqrt,
    /// A signed `i64` to the nearest `f64`.
    I64ToF64,
    /// An `f64` to an `i64`, toward zero, saturating (NaN is 0).
    F64ToI64,
    /// An `f64` rounded to the nearest `f32`, as that `f32`'s bits in an `i32`.
    F64ToF32Bits,
    /// An `f32`'s bits in an `i32`, as the `f64` of the same value (exact).
    F32BitsToF64,
    /// An `f64`'s bits as an `i64` (where the canonical ABI joins a float with an
    /// integer in one slot).
    F64Bits,
    /// An `i64`'s bits as the `f64` they are (the maths runtime builds floats from
    /// their bits, as libm does).
    F64FromBits,
    /// An `f64` rounded to the nearest `f32`.
    F64ToF32,
    /// An `f32` as the `f64` of the same value (exact): a host's `f32` result.
    F32ToF64,
}

/// How a load or store reads memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemTy {
    I32,
    I64,
    /// One byte, zero-extended into an `i32`.
    U8,
    F64,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Expr {
    Op(Operand),
    /// Both operands have type `ty`; a comparison gives an `i32`.
    Bin(BinOp, ValTy, Operand, Operand),
    Un(UnOp, ValTy, Operand),
    Load {
        ty: MemTy,
        addr: Operand,
        offset: u32,
    },
    /// The memory's size in 64 KiB pages.
    MemorySize,
    /// Grow the memory by this many pages: the old size, or -1.
    MemoryGrow(Operand),
}

/// A place in source: a file of the module, a 1-based line and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SrcPos {
    pub file: u32,
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Inst {
    Set(Local, Expr),
    SetGlobal(GlobalId, Operand),
    Store {
        ty: MemTy,
        addr: Operand,
        offset: u32,
        value: Operand,
    },
    /// Copy `len` bytes from `src` to `dst`.
    Copy {
        dst: Operand,
        src: Operand,
        len: Operand,
    },
    /// Set `len` bytes at `dst` to zero: one instruction, whatever the length.
    Zero {
        dst: Operand,
        len: Operand,
    },
    Call {
        callee: Callee,
        args: Vec<Operand>,
        results: Vec<Local>,
    },
    Block(Vec<Inst>),
    Loop(Vec<Inst>),
    If {
        cond: Operand,
        then: Vec<Inst>,
        otherwise: Vec<Inst>,
    },
    /// Branch out of the `depth`-th enclosing `Block`/`If` (or to the start of a
    /// `Loop`), as wasm's `br`.
    Br(u32),
    BrIf(Operand, u32),
    Return(Vec<Operand>),
    Trap,
    /// A statement starts here: a row of the line table.
    Pos(SrcPos),

    // ---- host instructions, rewritten by a host backend ----
    /// Call host binding `binding` with flattened arguments.
    HostCall {
        binding: BindingId,
        args: Vec<Operand>,
        results: Vec<Local>,
    },
    /// A runtime fault: say why (`site` is an entry of the module's site table), then
    /// trap. `subject` is the durable id of the entity the run is about, if any.
    /// `text`, when there is one, is the reason as the run worked it out (where it is
    /// and how long), with the values it names in it; `reason` is then its words
    /// without them.
    Fault {
        site: u32,
        reason: String,
        subject: Option<Operand>,
        text: Option<[Operand; 2]>,
    },
    /// An op on a conserved value (a `Ty::Conserved`: a host kind of the
    /// `conserved` class, Manifold's `amount`; decisions O7), which the host keeps:
    /// made, moved between a unit's var and the run, split, merged and spent, never
    /// copied or lost. `args` and `results` by op:
    ///
    /// | Op | args | results |
    /// |---|---|---|
    /// | `Mint` | count `i64`, reason (ptr, len) | held `i32` |
    /// | `Take` | entity id `i64`, count `i64` | status `i32`, held `i32` |
    /// | `Put` | entity id `i64`, held `i32` | |
    /// | `ValueOf` | entity id `i64` | value `i64` |
    /// | `Split` | held `i32`, count `i64` | status `i32`, held `i32` |
    /// | `Merge` | into `i32`, other `i32` | |
    /// | `Burn` | held `i32`, reason (ptr, len) | |
    /// | `HeldValue` | held `i32` | value `i64` |
    /// | `TakeAt` | entity id `i64`, cell (ptr, len), count `i64` | status `i32`, held `i32` |
    /// | `PutAt` | entity id `i64`, cell (ptr, len), held `i32` | |
    /// | `ValueOfAt` | entity id `i64`, cell (ptr, len) | value `i64` |
    ///
    /// The `…At` ops are on a cell the run names: a map entry's, `listings/7` [A5].
    /// A status is -1 for success, else the case of the prelude's error enum for
    /// conserved values (Manifold's `AmountError`: `not_enough`, `busy`); any other
    /// failure is a fault of the run. The backend lowers each onto the host's store.
    Conserved {
        op: ConservedOp,
        args: Vec<Operand>,
        results: Vec<Local>,
    },
    /// An op only the host gives meaning ([`HostOp`]), by its name: the backend
    /// rewrites it into calls before code generation. `args` are the run's values
    /// it takes and `results` what it gives, flat.
    HostOp {
        op: HostOp,
        args: Vec<Operand>,
        results: Vec<Local>,
    },
    /// `emit event` on the entity whose durable id is `subject`: handlers run
    /// after this run, as runs of their own; a failed run emits nothing (D4).
    Emit {
        component: String,
        event: String,
        public: bool,
        subject: Operand,
        /// The values the event carries, flat, in its order.
        args: Vec<Operand>,
    },
    /// Open a nested run: what follows until its [`Inst::RunEnd`] is undone
    /// together (A2).
    RunBegin,
    /// Close the nested run: kept when `ok` is nonzero, undone otherwise.
    RunEnd {
        ok: Operand,
    },
}

/// `Inst`'s clone, written out: generated code nests as deep as its source (call K:
/// 256 levels, and a loop or a guarded statement is two instructions deep), and a
/// derived clone keeps room in its frame for every kind of instruction at each level
/// (about 2 KiB in a debug build). Here the kinds that hold lists are cloned from a
/// small frame and the rest from a function of their own.
impl Clone for Inst {
    fn clone(&self) -> Self {
        match self {
            Inst::Block(b) => Inst::Block(clone_list(b)),
            Inst::Loop(b) => Inst::Loop(clone_list(b)),
            Inst::If {
                cond,
                then,
                otherwise,
            } => Inst::If {
                cond: cond.clone(),
                then: clone_list(then),
                otherwise: clone_list(otherwise),
            },
            flat => flat.clone_flat(),
        }
    }
}

/// A list of instructions, cloned: one frame a level here, where the standard
/// library's slice clone takes three.
fn clone_list(list: &[Inst]) -> Vec<Inst> {
    let mut out = Vec::with_capacity(list.len());
    for i in list {
        out.push(i.clone());
    }
    out
}

impl Inst {
    /// The clone of an instruction that holds no list of instructions.
    fn clone_flat(&self) -> Inst {
        match self {
            Inst::Set(l, e) => Inst::Set(*l, e.clone()),
            Inst::SetGlobal(g, o) => Inst::SetGlobal(*g, o.clone()),
            Inst::Store {
                ty,
                addr,
                offset,
                value,
            } => Inst::Store {
                ty: *ty,
                addr: addr.clone(),
                offset: *offset,
                value: value.clone(),
            },
            Inst::Copy { dst, src, len } => Inst::Copy {
                dst: dst.clone(),
                src: src.clone(),
                len: len.clone(),
            },
            Inst::Zero { dst, len } => Inst::Zero {
                dst: dst.clone(),
                len: len.clone(),
            },
            Inst::Call {
                callee,
                args,
                results,
            } => Inst::Call {
                callee: callee.clone(),
                args: args.clone(),
                results: results.clone(),
            },
            Inst::Br(d) => Inst::Br(*d),
            Inst::BrIf(c, d) => Inst::BrIf(c.clone(), *d),
            Inst::Return(v) => Inst::Return(v.clone()),
            Inst::Trap => Inst::Trap,
            Inst::Pos(p) => Inst::Pos(*p),
            Inst::HostCall {
                binding,
                args,
                results,
            } => Inst::HostCall {
                binding: *binding,
                args: args.clone(),
                results: results.clone(),
            },
            Inst::Fault {
                site,
                reason,
                subject,
                text,
            } => Inst::Fault {
                site: *site,
                reason: reason.clone(),
                subject: subject.clone(),
                text: text.clone(),
            },
            Inst::Conserved { op, args, results } => Inst::Conserved {
                op: op.clone(),
                args: args.clone(),
                results: results.clone(),
            },
            Inst::HostOp { op, args, results } => Inst::HostOp {
                op: op.clone(),
                args: args.clone(),
                results: results.clone(),
            },
            Inst::Emit {
                component,
                event,
                public,
                subject,
                args,
            } => Inst::Emit {
                component: component.clone(),
                event: event.clone(),
                public: *public,
                subject: subject.clone(),
                args: args.clone(),
            },
            Inst::RunBegin => Inst::RunBegin,
            Inst::RunEnd { ok } => Inst::RunEnd { ok: ok.clone() },
            // The kinds that hold lists: `clone` takes them.
            Inst::Block(_) | Inst::Loop(_) | Inst::If { .. } => self.clone(),
        }
    }
}

/// An op of the host's own ([`Inst::HostOp`]): its name, which the host's backend
/// matches on, and its fixed values, which are no run's (a property's name, a type's
/// key, a site). The core gives it no meaning beyond its values going in and out.
///
/// Lowering emits the names [`host_ops`] lists; a host's backend lowers each it is
/// given, and a backend that meets an op it doesn't know refuses the build.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HostOp {
    /// The op's name (`random`, `prop.get`).
    pub name: String,
    /// Its fixed values, in the order its name's docs give.
    pub imm: Vec<Imm>,
}

/// A fixed value of a [`HostOp`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Imm {
    Text(String),
    Int(u64),
}

impl HostOp {
    /// Op `name` with fixed values `imm`.
    pub fn new(name: &str, imm: Vec<Imm>) -> Self {
        HostOp {
            name: name.to_string(),
            imm,
        }
    }

    /// Fixed value `i` as text, if it is.
    pub fn text(&self, i: usize) -> Option<&str> {
        match self.imm.get(i)? {
            Imm::Text(s) => Some(s),
            Imm::Int(_) => None,
        }
    }

    /// Fixed value `i` as a number, if it is.
    pub fn int(&self, i: usize) -> Option<u64> {
        match self.imm.get(i)? {
            Imm::Int(n) => Some(*n),
            Imm::Text(_) => None,
        }
    }
}

/// The names of the [`HostOp`]s lowering emits, each with its fixed values, its
/// args and its results.
pub mod host_ops {
    /// `random(in:)`: a whole number from the first arg to the second, both in,
    /// drawn by the host for the run's subject (the third arg, its lasting id) and
    /// the call's site (fixed value 0, an `Int`: a hash of the call's place in the
    /// mod's code), the same on every machine that runs it [T4]. Every host that
    /// runs code calling `random(in:)` answers it.
    pub const RANDOM: &str = "random";
    /// A property of the unit the run is about, by its name (fixed value 0) in the
    /// unit's definition: a whole number (`i64`), or a bool as an `i32` [B2].
    /// bridge(stage 5c): emitted for the checker's block-property node until it is
    /// a host node the backend lowers itself.
    pub const PROP_GET: &str = "prop.get";
    /// Set that property (fixed value 0) to the arg [B2]. bridge(stage 5c).
    pub const PROP_SET: &str = "prop.set";
    /// Property `name` (fixed value 1) of a value read as host type `key` (fixed
    /// value 0), the value the arg (`world.block_at(p, as: @base:farmland)?.moisture`)
    /// [B6; blocks-1]. bridge(stage 5c).
    pub const PROP_OF: &str = "prop.of";
}

/// Which op on a conserved value ([`Inst::Conserved`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ConservedOp {
    /// Of the conserved type named `kind` (`Coins`).
    Mint {
        kind: String,
    },
    /// From the cell of var `var` of unit `unit`.
    Take {
        unit: String,
        var: String,
    },
    Put {
        unit: String,
        var: String,
    },
    ValueOf {
        unit: String,
        var: String,
    },
    Split,
    Merge,
    Burn,
    HeldValue,
    /// [`ConservedOp::Take`] from a cell of unit `unit` the run names.
    TakeAt {
        unit: String,
    },
    PutAt {
        unit: String,
    },
    ValueOfAt {
        unit: String,
    },
}

/// A function that saves every frame of a run's table and gives a token for
/// [`RESTORE_FRAMES`]: the host backend provides it, since it knows the frames.
pub const SAVE_FRAMES: &str = "patina.frames.save";
/// Put the frames [`SAVE_FRAMES`] saved back: a failed call leaves no trace (A2).
pub const RESTORE_FRAMES: &str = "patina.frames.restore";
/// Write the run's frames back to the host before a call on another entity, so
/// what that call reads of this run's entity is what the run has made of it. The
/// host backend provides it.
pub const FLUSH_FRAMES: &str = "patina.frames.flush";
/// Read the run's frames again after a call on another entity: the call may have
/// come back to this run's entity and changed it, or failed and been undone.
pub const RELOAD_FRAMES: &str = "patina.frames.reload";
/// The entry the host backend provides for calling component function `f` of the
/// mod on another entity: `patina.remote.CoinPurse.earn(handle, id, params…)`.
/// `(id ptr, id len) -> bool`: whether the dependency with that id loaded
/// (`calls.is-loaded`), which `if mod` asks [crossmod-1 O, the engine's E2].
pub const MOD_LOADED: &str = "patina.host.mod_loaded";

/// The entry the host backend provides for `entity.Trait?` of trait `t` (by its index
/// in the prelude's traits): `(handle i64) -> (found i32, thing…)`, the first
/// offering component the engine names for the entity (`entity.offering-on`)
/// [crossmod-1 T, the engine's E6].
pub fn thing_on_entry(t: u16) -> String {
    format!("patina.thing_on.{t}")
}

pub fn remote_entry(qualified: &str) -> String {
    format!("patina.remote.{qualified}")
}
/// The entry the host backend provides for a call of a dependency's function that
/// waits [crossmod-1 W]: `(handle i64, id i64, params…) -> (waiting i32, key i64,
/// results…)`, its results as [`lower::flat_result`] lays them out. It answers at
/// once (`waiting` 0) or with the signal key the result comes on.
pub fn remote_wait_entry(qualified: &str) -> String {
    format!("patina.remote_wait.{qualified}")
}
/// The entry that reads the result a waiting call's signal brought (a
/// `CallResult`'s bytes): `(ptr i32, len i32) -> results…` [crossmod-1 W].
pub fn remote_answer_entry(qualified: &str) -> String {
    format!("patina.remote_answer.{qualified}")
}
/// Whether a call of [`remote_entry`] from a run on one entity onto another needs
/// the run's frames written back before it and read again after:
/// `patina.guard.remote.CoinPurse.earn(own handle, target's handle) -> bool`. The
/// host backend provides it, since the answer is the callee's: code that cannot
/// reach beyond its own entity cannot see or change the caller's, unless the two
/// are one entity. Code that reaches further but only to some components
/// (`Names::framed_guards`) is also given the caller's frame table first: it sees
/// and changes only those, of which the table says which the run holds.
pub fn remote_guard(qualified: &str) -> String {
    format!("patina.guard.remote.{qualified}")
}
/// The same for a call through a trait:
/// `patina.guard.trait.Freezable.freeze(own handle, thing's handle, thing's component) -> bool`.
pub fn trait_guard(name: &str) -> String {
    format!("patina.guard.trait.{name}")
}

/// The entry the host backend provides for a list operation's bulk read of one var
/// of one of the mod's components on each entity of a list [lists-seams S7]:
/// `patina.bulk.Health.hp#get(rows, n) -> values`, one row a list item: whether it
/// was read, then the var's flat values (eight bytes each), as the getter would give
/// each.
pub fn bulk_entry(getter: &str) -> String {
    format!("patina.bulk.{getter}")
}

/// The entry the host backend provides for a loop calling a trait's function on
/// each thing of a list, nothing else in its body [lists-seams S6]:
/// `patina.each.Freezable.freeze(rows, n, params…)`. It calls the function on each
/// thing in list order, as the loop would: the mod's own things directly, runs of
/// other mods' in one `calls.call-each`. Only in a mod whose things are narrow.
pub fn trait_each_entry(name: &str) -> String {
    format!("patina.each.{name}")
}

/// The entry the host backend provides for a function a trait promises, called on
/// a thing that offers it, whichever mod's component that is [X3]:
/// `patina.trait.Freezable.freeze(handle, id, component, params…)`. One per
/// function of a trait the mod calls, never one per offerer.
pub fn trait_entry(name: &str) -> String {
    format!("patina.trait.{name}")
}
/// The entry the host backend provides for a function a trait promises, called on
/// the item run's own stack through the one item component of its kind that
/// offers it [items-1, R12.5]: `patina.item_trait.Glowing.glow(params…)`, which
/// does nothing when none does.
pub fn item_trait_entry(name: &str) -> String {
    format!("patina.item_trait.{name}")
}
/// The entry the host backend provides for finding everything that offers a
/// trait: `patina.query.trait.Freezable(has_region, within, x, y, z) -> (ptr, len)`,
/// a list of things ([`THING_BYTES`] each), nearest first when there is a region.
pub fn query_trait_entry(name: &str) -> String {
    format!("patina.query.trait.{name}")
}
/// The same for every entity carrying a component of the mod: a list of entities
/// ([`ENTITY_BYTES`] each).
pub fn query_component_entry(name: &str) -> String {
    format!("patina.query.component.{name}")
}
/// `(found, peer, id high, id low)` of the connected player whose body an entity
/// (by its handle) is. The host backend provides it.
pub const PLAYER_OF: &str = "patina.host.find_player";
/// `patina.data.decode.<Struct>(bytes, len, cells)`: a struct a data record holds,
/// decoded from its canonical bytes into eight-byte cells, one a flat value (the
/// backend makes one for each struct a trait call names) [Q2; rung 13].
pub const DATA_DECODE: &str = "patina.data.decode.";
/// `patina.data.names.<trait>(name, len) -> (list, n)`: a trait value's struct's
/// names, today's then its old ones (`was`), newest first, as a `[string]`; the
/// backend makes it [Q7; versioning-1].
pub const TRAIT_NAMES: &str = "patina.data.names.";
/// `patina.data.offer.<trait>(name, len, bytes, n) -> (offer, cells)`: a trait value
/// in its bytes form worked out once: its struct's place among the trait's offering
/// structs ([`lower::trait_offers`]), and that struct decoded into eight-byte cells;
/// offer -1 when the mod knows no struct of that name. A data row the mod keeps holds
/// its trait values decoded already: their length cell is `-(offer + 1)` and their
/// bytes cell the cells' address (the backend makes one for each trait called).
pub const DATA_OFFER: &str = "patina.data.offer.";
/// `patina.data.call_struct.<trait>.<method>(name, len, bytes, n, args…) -> result`:
/// a call through a trait value whose struct is another mod's, keyed
/// `<namespace>::<Name>` with its fields after their length (base-lib-4 E19), made
/// through the host's `calls.call-struct` to the mod that offers it: a dependency's
/// struct in the mod's own data, or a dependent's in a library's [Q2, K5;
/// trait-remainders]. A bare name the mod doesn't know fails the run in words. The
/// backend makes one for each such call.
pub const DATA_CALL_STRUCT: &str = "patina.data.call_struct.";
/// `patina.data.call_script(name, len, entity, id, player…) -> bool`: a `Script`
/// value none of the mod's own functions answers to, with the run's entity (whose
/// world the script reads) [Q1; the owner's decision, 2026-12-05]. A
/// name keyed by another mod (`<mod>::world.Farm.ripe`), as the engine keys a
/// script its dependent's data wrote, is that mod's function, called through the
/// host's `calls.call-script`; any other name, and a call the host can't make, is
/// `false`. The backend makes it.
pub const DATA_CALL_SCRIPT: &str = "patina.data.call_script";
/// `patina.data.all.<kind>() -> (items, count)`: every entry of the mod's kind of
/// data `kind`, decoded, as a list (the backend makes one for each kind read).
pub const DATA_ALL: &str = "patina.data.all.";
/// `patina.data.revision.<k>() -> revision`: [`DATA_ALL`]'s kind's revision, as
/// `data-kinds.revision` gives it [rung 13].
pub const DATA_REVISION: &str = "patina.data.revision.";
/// `patina.asset_setting.<form>.<host type>(frame, offset)`: an asset setting kept as
/// its dense id ([`ASSET_ID_MARK`]) made its key, in its slot, the first time a run
/// reads it (criterion 4's C05). `form` is `key` (the slot's two cells), `opt` (a tag,
/// then the two cells) or `list` (the rows, each so, and their count, marked while
/// any row is). The backend makes one for each called; lowering calls it only for
/// the host types [`lower::Names::kept_assets`] names.
pub const ASSET_SETTING: &str = "patina.asset_setting.";
/// The length an asset setting's slot holds while it is still its dense id (the
/// pointer cell then holds the id), and the bit a list setting's count holds while
/// its rows are: no key or list is that long.
pub const ASSET_ID_MARK: i32 = i32::MIN;
/// `patina.print.<level>(text, len, site)`: a line in the script log, at level 0
/// (info), 1 (warn) or 2 (error), with the print's site.
pub const PRINT: &str = "patina.print.";
/// `patina.print_text.<level>(message, len, site)`: [`PRINT`] of text for each
/// reader, the host's message (its key and arguments, in the host's wire form). The
/// host backend writes it to the log as its key and arguments where the host takes
/// text, else as its key [C11; screens-text-1 E5].
pub const PRINT_TEXT: &str = "patina.print_text.";
/// `patina.client.owners.<c>(ctx)`: client code is about to read a `sync(owner)` var
/// of the needed component `c` (by index), which only its owner's machine is sent.
/// The host backend provides it, since it knows what the run's table says of the
/// part: on a machine that doesn't have the part it ends the run, as reading `me`
/// before there is one does [P6; the owner's rule, 2026-11-24].
pub const OWNERS_PART: &str = "patina.client.owners.";
/// `patina.client.remote.<c>.<part>(handle) -> frame`: component `c`'s part on another
/// entity as this machine holds it, decoded into a fresh frame of `c`, for client
/// code's `other.Part.reach` [D3]. `<part>` is `sync`, `owner` or `settings`. The
/// host backend provides it; when the machine doesn't hold the part (the entity is
/// out of view or lacks the component, or the part is its owner's) it ends the run
/// quietly, as reading `me` before there is one does.
pub const REMOTE_PART: &str = "patina.client.remote.";

/// [`REMOTE_PART`]'s name for component `c`'s part `part`.
pub fn remote_part_name(c: u16, part: &str) -> String {
    format!("{REMOTE_PART}{c}.{part}")
}
/// `patina.add.<c>(handle, id)`: the mod's component `c` (by index) added to the
/// entity with its starting values when the entity has none (the backend makes one
/// for each component code adds) [rung 13].
pub const ADD_COMPONENT: &str = "patina.add.";

/// `patina.brush.named(key, len) -> (value, type)`: a block a brush's code names.
/// The lowering calls it; the backend turns each call into a read of the stroke's
/// table of the brush's named blocks, which the editor resolves when the stroke
/// starts (Enki K10) [rung 16, stage 4 decision A].
pub const BRUSH_NAMED: &str = "patina.brush.named";
/// The type of a block whose value the editor gave no type: it is the same block
/// only as itself [rung 16].
pub const BRUSH_NO_TYPE: i32 = -1;
/// `patina.brush.random(low, high) -> i64`: a draw in a brush's code, from the
/// stroke's seed and the position [E2, E3].
pub const BRUSH_RANDOM: &str = "patina.brush.random";
/// A thing in a list: its entity's handle and lasting id, and the type id of the
/// component on it that offers the trait, eight bytes each.
pub const THING_BYTES: u32 = 24;
/// A thing in a mod that can need a block's lasting form ([`lower::wide_things`]):
/// its handle, its offer, and its lasting form (an entity's id, or a cell), six
/// eight-byte values.
pub const WIDE_THING_BYTES: u32 = 48;
/// An entity in a list: its handle and its lasting id, in a row as wide as a
/// thing's. A list is the host's answer as it gave it (`entity.offering`'s rows),
/// and a row there also holds the component it was found by, which a list of
/// entities does not read.
pub const ENTITY_BYTES: u32 = THING_BYTES;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Function {
    /// Its qualified name: `Counter.use`, or `patina.rt.alloc` for runtime code.
    pub name: String,
    pub params: Vec<ValTy>,
    pub results: Vec<ValTy>,
    /// Every local, parameters first.
    pub locals: Vec<ValTy>,
    pub body: Vec<Inst>,
    /// Where it is declared, for its `function` record; `None` for generated code,
    /// which the debug section names without a place.
    pub decl: Option<SrcPos>,
}

impl Function {
    pub fn new(name: impl Into<String>, params: Vec<ValTy>, results: Vec<ValTy>) -> Self {
        Function {
            name: name.into(),
            locals: params.clone(),
            params,
            results,
            body: Vec::new(),
            decl: None,
        }
    }

    pub fn local(&mut self, ty: ValTy) -> Local {
        self.locals.push(ty);
        Local(self.locals.len() as u32 - 1)
    }

    pub fn param(&self, i: usize) -> Local {
        Local(i as u32)
    }

    pub fn ty_of(&self, l: Local) -> ValTy {
        self.locals[l.0 as usize]
    }
}

/// A source file of the module, for the debug section.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceFile {
    /// Relative to the mod's root: `scripts/counter.pta`.
    pub path: String,
    pub sha256: [u8; 32],
    pub library: bool,
}

/// A runtime fault's or a `print`'s place, by site number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Site {
    pub pos: SrcPos,
}

/// A cost label: a handler, task or timer (script-diagnostics §4.2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Label {
    pub name: String,
    pub pos: SrcPos,
}

/// A record of the host's own in the debug section (script-diagnostics §3.1): its
/// kind and its bytes, written after the core's records, in order. What it says is
/// the host's, and so is the runtime that reads it (Manifold's effect records say
/// where a predicted handler's code makes each effect the engine compares). The
/// core's kinds are 1 to 6, so a host's is [`HostRecord::FIRST_KIND`] or more.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HostRecord {
    /// The record's kind: [`HostRecord::FIRST_KIND`] or more.
    pub kind: u8,
    /// Its bytes, as the host's runtime reads them.
    pub payload: Vec<u8>,
}

impl HostRecord {
    /// The first kind a host's record may take: the core's are below it.
    pub const FIRST_KIND: u8 = 7;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Import {
    pub module: String,
    pub name: String,
    pub params: Vec<ValTy>,
    pub results: Vec<ValTy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Export {
    pub name: String,
    pub func: String,
}

/// A whole module, before layout.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Module {
    pub imports: Vec<Import>,
    pub functions: Vec<Function>,
    pub exports: Vec<Export>,
    pub data: Vec<Vec<u8>>,
    /// Mutable `i32` globals with their starting values. Globals 0 and 1 are the
    /// heap pointer and the heap's base: the wasm backend sets both to the first byte
    /// after the data segments when it lays the module out.
    pub globals: Vec<i32>,
    pub files: Vec<SourceFile>,
    pub sites: Vec<Site>,
    pub labels: Vec<Label>,
    /// The host's own debug records ([`HostRecord`]), in the order they are
    /// written.
    pub host_records: Vec<HostRecord>,
}

/// The heap pointer: where the next allocation goes.
pub const HEAP: GlobalId = GlobalId(0);
/// Where the heap starts: the heap pointer is reset to it at every call.
pub const HEAP_BASE: GlobalId = GlobalId(1);

impl Module {
    /// An empty module with the heap globals in place.
    pub fn new() -> Self {
        Module {
            globals: vec![0, 0],
            ..Default::default()
        }
    }

    pub fn data(&mut self, bytes: impl Into<Vec<u8>>) -> DataId {
        let bytes = bytes.into();
        if let Some(i) = self.data.iter().position(|d| *d == bytes) {
            return DataId(i as u32);
        }
        self.data.push(bytes);
        DataId(self.data.len() as u32 - 1)
    }

    pub fn global(&mut self, init: i32) -> GlobalId {
        self.globals.push(init);
        GlobalId(self.globals.len() as u32 - 1)
    }

    pub fn site(&mut self, pos: SrcPos) -> u32 {
        self.sites.push(Site { pos });
        self.sites.len() as u32 - 1
    }

    pub fn label(&mut self, name: impl Into<String>, pos: SrcPos) -> u32 {
        self.labels.push(Label {
            name: name.into(),
            pos,
        });
        self.labels.len() as u32 - 1
    }

    pub fn import(&mut self, import: Import) {
        if !self
            .imports
            .iter()
            .any(|i| i.module == import.module && i.name == import.name)
        {
            self.imports.push(import);
        }
    }

    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.name == name)
    }
}
