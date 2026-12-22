//! Typed bodies: the checker's output and lowering's only input. Every expression
//! carries its type, every name its definition and every call its target.

use patina_host::BindingId;
use patina_syntax::TextRange;

use crate::ty::Ty;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Local {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub range: TextRange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    /// Whole-number division, rounding down [B8].
    Div,
    /// The remainder, rounding down [B8].
    Rem,
    /// Exact division of floats.
    FDiv,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    /// `min(a, b)`: the lesser of two numbers of one type.
    Min,
    /// `max(a, b)`: the greater.
    Max,
}

impl BinOp {
    pub fn parse(op: &str) -> Option<BinOp> {
        Some(match op {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "div" => BinOp::Div,
            "%" => BinOp::Rem,
            "/" => BinOp::FDiv,
            "==" => BinOp::Eq,
            "!=" => BinOp::Ne,
            "<" => BinOp::Lt,
            "<=" => BinOp::Le,
            ">" => BinOp::Gt,
            ">=" => BinOp::Ge,
            "&&" => BinOp::And,
            "||" => BinOp::Or,
            _ => return None,
        })
    }
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "div",
            BinOp::Rem => "%",
            BinOp::FDiv => "/",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
            BinOp::Min => "min",
            BinOp::Max => "max",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Ty,
    pub range: TextRange,
}

impl Expr {
    /// An expression that is a mistake, already reported: of no type, so nothing
    /// said of it again.
    pub fn error(range: TextRange) -> Expr {
        Expr {
            kind: ExprKind::Error,
            ty: Ty::Error,
            range,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub enum ExprKind {
    Int(i64),
    /// A float or a quantity in its canonical unit, as its bits.
    Float(u64),
    Bool(bool),
    /// Whether the dependency with this id loaded, as its mod asks the engine:
    /// `if mod beltworks` [X5; crossmod-1 O, the engine's E2].
    ModLoaded(String),
    Str(String),
    /// An asset by key: `base:brass_key`.
    Asset(String),
    /// A case of a prelude enum.
    EnumCase(u16, u16),
    Local(LocalId),
    /// A var of the body's own unit, by its index.
    Var(usize),
    /// A setting of the body's own unit, by its index.
    Setting(usize),
    /// The entity the unit is on: `entity`.
    SelfEntity,
    /// A node of the host's own ([`HostExpr`]): its dialect builds it, its backend
    /// lowers it.
    Host(Box<HostExpr>),
    /// A needed unit (`hinge`), by its index in the mod: only a call's receiver.
    Need(u16),
    /// A synced var of a needed unit, read by client code [P6].
    NeedVar {
        unit: u16,
        var: usize,
    },
    /// A needed unit's setting, read by client code [D2]: its settings part
    /// goes to every machine that sees the entity.
    NeedSetting {
        unit: u16,
        setting: usize,
    },
    /// A synced var (or, with `setting`, a setting) of `unit` on
    /// another entity, read by client code as this machine holds it: `tower.Part.reach`,
    /// `world.Board.playing` [D3]. `member` is the var's or the setting's index.
    RemoteRead {
        entity: Box<Expr>,
        unit: u16,
        member: usize,
        setting: bool,
    },
    /// A player's body: a `Player` where an `Entity` is wanted.
    BodyOf(Box<Expr>),
    /// A placed thing or a team where an `Entity` is wanted: the entity its lasting
    /// id names, or one that is gone [rung 13].
    PlacedEntity(Box<Expr>),
    /// `data.all(Chapter)`: every entry of the mod's kind of data `kind` (by index
    /// in the prelude's data kinds), in key order [Q2; rung 13].
    DataAll {
        kind: u16,
    },
    /// `data.revision(Chapter)`: a number that changes whenever the kind's entries
    /// or schema do [rung 13, spec 1.14].
    DataRevision {
        kind: u16,
    },
    /// `[]` where a list is wanted: a list a run builds starts empty [rung 13].
    EmptyList,
    /// What a `string` is asked: `s.starts_with(p)`, `s.after(p)` [rung 13, after
    /// stage 6], `s.length`, `s.split(by: x)` … [C02]. `arg` is what a function takes
    /// (the string it looks for, or a count); a property takes none.
    StrOp {
        op: StrOp,
        s: Box<Expr>,
        arg: Option<Box<Expr>>,
    },
    /// `print(…)`, `print.warn(…)`, `print.error(…)`: a line in the script log at
    /// level 0, 1 or 2 (debugging decisions, 2026-11-09). With `memory`,
    /// `print.memory(…)`: the line at level 0 is the words, then the bytes the run's
    /// heap holds when the line is written. The count is never a value the code
    /// holds: it depends on the compiler's build, so it only goes to the log.
    Print {
        level: u8,
        text: Box<Expr>,
        memory: bool,
    },
    /// `entity.add(C)`: the mod's own `unit` added to the entity
    /// with its starting values, when the entity has none [rung 13].
    AddUnit {
        entity: Box<Expr>,
        unit: u16,
    },
    /// `out.add(q)`: an item added to the end of a list a run keeps in a `var`
    /// local [rung 13].
    ListAdd {
        local: LocalId,
        item: Box<Expr>,
    },
    /// `xs[i]`: the item at place `i`, counted from 0, if there is one (a `T?`)
    /// [T3; lang-core-2].
    ListAt {
        list: Box<Expr>,
        index: Box<Expr>,
    },
    /// Item `index` of `list`, a place known to be in it: a `for` over a list that
    /// waits is a `while` over the list and its place [lang-core-2].
    ListItem {
        list: Box<Expr>,
        index: Box<Expr>,
    },
    /// `xs[i] = v` (`xs[i] += v` with `op`): `list` with item `i` replaced, a new
    /// list; an `i` outside the list fails the run at the line [lang-core-2].
    ListSet {
        list: Box<Expr>,
        index: Box<Expr>,
        op: Option<BinOp>,
        value: Box<Expr>,
    },
    /// A change to the list in `place`, which is written back: `insert(v, at: i)`,
    /// `remove(at: i)` (the item taken out, a `T?`), or `add(v)` to a list that is
    /// not a `var` local's [lang-core-2]. `index` is `i`, `value` is `v`.
    ListEdit {
        edit: ListEdit,
        place: Place,
        index: Option<Box<Expr>>,
        value: Option<Box<Expr>>,
    },
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    /// A host binding on a receiver: `by.tell("Hi")`, `player.inventory`.
    HostCall {
        binding: BindingId,
        receiver: Box<Expr>,
        args: Vec<Expr>,
        /// Why the host cannot run it, when it has no target: the call fails the run.
        missing: Option<String>,
    },
    /// A function of the mod on the same entity: the body's own unit's, or a
    /// needed one's (`hinge.toggle()`).
    Call {
        unit: u16,
        func: usize,
        qualified: String,
        args: Vec<Expr>,
        /// What it fails with, when it can fail.
        fails: Option<Ty>,
        /// It waits, so this call is a wait site of the caller, named by its text
        /// (`count_down()`) [M3].
        waits: Option<String>,
    },
    /// `start f()`: a task running `f` alongside, owned by the unit [M3].
    Start {
        unit: u16,
        func: usize,
        qualified: String,
        args: Vec<Expr>,
        /// The function's parameters' types: its start's layout.
        params: Vec<Ty>,
    },
    /// `none` of an optional type [F1].
    None,
    /// `x?.f()`: `then` (which reads `local`) when `value` isn't `none`.
    OptChain {
        value: Box<Expr>,
        local: LocalId,
        then: Box<Expr>,
    },
    /// An enum value's case name, as players read it: `winner.name`.
    EnumName(Box<Expr>),
    /// A data record's trait value in a `string`: its struct's name (`"Collect"`)
    /// [rung 13, after stage 6].
    TraitName(Box<Expr>),
    /// `x.names`: a trait value's struct's names, today's then its old ones (`was`),
    /// newest first, a `[string]` [Q7; versioning-1].
    TraitNames(Box<Expr>),
    /// `"{n} left"`: text with values in it [C11].
    Interp(Vec<InterpPart>),
    /// `wait …`: the run pauses here [M2, O4].
    Wait(Box<Wait>),
    /// A function of a mod unit on another entity: `player.CoinPurse.earn(1)`.
    RemoteCall {
        entity: Box<Expr>,
        unit: u16,
        func: usize,
        qualified: String,
        args: Vec<Expr>,
        fails: Option<Ty>,
        /// A dependency's function that waits: the call's site, as a wait's name
        /// (`mod::Component.fn()`), and the caller waits with it as one task
        /// [X4, M3; crossmod-1 W]. None for any other.
        waits: Option<String>,
    },
    /// A data script value ([`crate::HostPrelude::script`]) none of the mod's own
    /// functions answers to, called with its one value for a `bool` [Q1; the owner's
    /// decision, 2026-12-05]: a name another mod's data wrote, keyed by that mod
    /// (`<mod>::world.Farm.ripe`), is that mod's function, which the host calls in it;
    /// any other name, and a call the host can't make, gives `false`. It computes
    /// only, as the function it calls must.
    ScriptCall {
        name: Box<Expr>,
        /// The value it is called with, of the type the host's data script takes.
        arg: Box<Expr>,
    },
    /// `random(in: 2..4)`: a whole number from `low` to `high`, both ends in, drawn
    /// from the world's seed so replays match [T4].
    Random {
        low: Box<Expr>,
        high: Box<Expr>,
    },
    /// `Coins.mint(n, reason: …)`: a new value of the mod's conserved type `kind`
    /// (its index among the mod's conserved types).
    Mint {
        kind: u16,
        count: Box<Expr>,
        reason: Box<Expr>,
    },
    /// An amount op on the body's own amount var (its cell): `balance.merge(c)`.
    ConservedVar {
        op: ConservedUse,
        var: usize,
        /// The var's name: its cell's path.
        name: String,
        args: Vec<Expr>,
    },
    /// An amount op on a value in flight: `coins.burn(reason: …)`.
    ConservedHeld {
        op: ConservedUse,
        target: Box<Expr>,
        args: Vec<Expr>,
    },
    /// `try call`: a failure passes up unchanged.
    Try(Box<Expr>),
    /// `call ?? value`.
    OrElse {
        value: Box<Expr>,
        default: Box<Expr>,
    },
    /// `call ?? return` / `call ?? fail .x`.
    OrExit {
        value: Box<Expr>,
        exit: Box<Stmt>,
    },
    /// `match call { … }` over a failing call: a success arm and failure cases.
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// `if c { … a } else { … b }` as a value.
    If {
        cond: Box<Expr>,
        then: Vec<Stmt>,
        then_value: Box<Expr>,
        otherwise: Vec<Stmt>,
        else_value: Box<Expr>,
    },
    /// `old.time_left` in an `upgrade`: the older copy's value of a var, which may
    /// be missing (its type is `T?`). Only as the value of an `if let` or the left
    /// of `??`, as any `T?` is read [O5].
    OldField(String),
    /// `round(x)`, `floor(x)`, `ceil(x)`: a float made a whole number [B8].
    ToInt(RoundMode, Box<Expr>),
    /// `sin(angle)`, `atan2(y, x)`, …: one of the maths functions, the engine's
    /// deterministic version on every host [P7], of its one or two arguments.
    Maths(Maths, Vec<Expr>),
    /// An int as the float of the same value: `/` divides exactly, and a quantity
    /// is scaled by a plain number, whole or not (`total / among`, `t * n`) [B8].
    ToFloat(Box<Expr>),
    /// A value where a `T?` is wanted: it is there [F1].
    Some(Box<Expr>),
    /// The value of a `T?` that a test before it found there: the thing an arm's
    /// `with Trait` asks for, under the arm's name.
    There(Box<Expr>),
    /// `value ?? default` over a `T?`: the value when it is there [F1, F11].
    OptOr {
        value: Box<Expr>,
        default: Box<Expr>,
    },
    /// `value ?? return` over a `T?`: the value, or the way out [F1, F11].
    OptExit {
        value: Box<Expr>,
        exit: Box<Stmt>,
    },
    /// A struct built from its fields [A4]: `fields` in their declared order, which
    /// is the struct's layout, and `order`, the indices of `fields` in the order
    /// their values are worked out: the given ones as written, then the ones left
    /// to their defaults (call A: `Pair(b: f(), a: g())` calls `f` first).
    StructLit {
        fields: Vec<Expr>,
        order: Vec<usize>,
    },
    /// Field `index` of a struct value, or a place's `x`, `y` or `z`.
    Field {
        base: Box<Expr>,
        index: usize,
    },
    /// A case of an enum whose cases carry values, with the case's values [A3].
    CaseValue {
        case: u16,
        args: Vec<Expr>,
    },
    /// A place's length or direction.
    VecOp(VecOp, Box<Expr>),
    /// `v.dot(w)`, `v.without(along: w)`: a Vec3 with another [K14; base-lib-4].
    VecWith(VecWith, Box<Expr>, Box<Expr>),
    /// A struct passed where a trait is wanted (a host function's `motion:
    /// Motion`): its type's name (snake case) and the value [X3].
    ToTrait {
        value: Box<Expr>,
        name: String,
    },
    /// `world.all(Freezable, within: 6m, of: place)`: everything that offers a
    /// trait or carries a unit, nearest first when a place is given, in the
    /// order of their ids when not [T1, X3].
    Query {
        of: QueryOf,
        /// `within:` and `of:`, together or not at all.
        region: Option<(Box<Expr>, Box<Expr>)>,
    },
    /// A function a trait promises, called on a thing that offers it: whichever
    /// mod's unit that is [X3]. `name` is `Freezable.freeze`.
    TraitCall {
        thing: Box<Expr>,
        trait_id: u16,
        method: usize,
        name: String,
        args: Vec<Expr>,
        /// What it fails with, when the trait's function can fail and the thing is
        /// another entity's (its failure crosses as its error's value; crossmod-1).
        fails: Option<Ty>,
        /// A forward's call ([`crate::made::forward`]): through the host whatever
        /// the thing is, never straight to a function of the mod's own, since the
        /// mod's own function of that name is this forward [stage 39].
        forward: bool,
    },
    /// The entity a thing is on: `thing.entity` [X3].
    ThingEntity(Box<Expr>),
    /// The unit of a per-handle kind a thing is, or none when it is an entity's:
    /// `thing.<kind word>` (Manifold's `thing.block`) [X3, X5]. A
    /// [`crate::Ty::FoundHandle`].
    ThingHandle(Box<Expr>),
    /// `entity.Freezable?`: the thing on the entity that offers trait `.1` (by its
    /// index in the prelude's traits), or none, as the engine answers
    /// (`entity.offering-on`) [C2, X3; crossmod-1 T, the engine's E6].
    ThingOn(Box<Expr>, u16),
    /// `self` where a trait the unit offers is wanted: the thing of the
    /// unit on `entity` (its own), whose offer is the unit's type id
    /// (the `fnv1a` of its key), as a kept thing's is.
    OwnThing {
        entity: Box<Expr>,
        offer: u64,
    },
    /// `player.CoinPurse?`: the entity (a player's body) when it carries the
    /// unit named `.1` (the mod's or a dependency's), else none: a
    /// `Remote?` [C2].
    UnitOn(Box<Expr>, String),
    /// How many a list holds: `things.count`.
    Count(Box<Expr>),
    /// `random(from: list)`: the list's item at `index` (a place drawn from 0 to
    /// one less than its count), a `T`; a run whose list has no item there (an
    /// empty list) fails [rung 16].
    ListDraw {
        list: Box<Expr>,
        index: Box<Expr>,
    },
    /// What a list is asked [T3]: `foes.first`, `foes.max_by(foe => …)`. With a
    /// closure, `param` is its parameter and `arg` what it gives for each item;
    /// for [`ListFn::Others`], `arg` is the entity left out.
    ListFn {
        kind: ListFn,
        list: Box<Expr>,
        param: Option<LocalId>,
        arg: Option<Box<Expr>>,
    },
    /// What a map in var `var` of the body's own unit is asked [A5]: an entry
    /// by its key (`listings[id]`, a `V?`; a look when `V` is unique), the entry
    /// taken out (`remove`), whether it has one (`contains`). `key` is the key.
    MapKey {
        op: MapOp,
        var: usize,
        key: Box<Expr>,
    },
    /// `listings.count`, `.keys`, `.values` [A5].
    MapAll {
        op: MapAll,
        var: usize,
    },
    /// What a map that is not read through its unit var is asked: an entry
    /// by its key (a `V?`; a `V` with `or`, the default worked out only when the
    /// key has none), whether it has one, or the entry taken out of a map a `var`
    /// local holds [A5; lang-core-2].
    MapAt {
        op: MapOp,
        home: MapHome,
        key: Box<Expr>,
        or: Option<Box<Expr>>,
    },
    /// `m[k] = v` on a map a `var` local holds: added, or put in place of what the
    /// key held [A5; lang-core-2].
    MapPut {
        local: LocalId,
        key: Box<Expr>,
        value: Box<Expr>,
    },
    /// `m.count`, `.keys`, `.values` of a map value [A5; lang-core-2].
    MapAllOf {
        op: MapAll,
        map: Box<Expr>,
    },
    /// `[:]` where a map is wanted: no rows [A5; lang-core-2].
    EmptyMap,
    /// `[1: a, 2: b]`: a map written out, its entries put in in written order (a
    /// repeated key replaces the value and keeps its first place) [A5; lang-core-4].
    MapOf(Vec<(Expr, Expr)>),
    /// `ticket.destroy()`: a unique struct's value spent on purpose, handed to
    /// nothing [A6; lang-core-4].
    Destroy(Box<Expr>),
    /// Whether a value of an enum (its cases carrying values or not) is case `case`:
    /// a nested pattern's test (`.go(.fast, _)`) [C18].
    CaseIs {
        value: Box<Expr>,
        case: u16,
    },
    /// Value `index` of case `case` of a value of an enum whose cases carry values,
    /// read whichever case it is (a nested pattern reads it only once
    /// [`ExprKind::CaseIs`] said so) [C18].
    CaseField {
        value: Box<Expr>,
        case: u16,
        index: u16,
    },
    /// Whether an entity (or a player's body) carries all of `with`, by name: an
    /// `Entity with Effects =>` arm's test, the same one `if let … with` makes [F2,
    /// C18].
    Has {
        value: Box<Expr>,
        with: Vec<String>,
    },
    /// `a..b`, `a until b`, `a down_to b`, each perhaps with `step s`: a range,
    /// its ends and step worked out in that order [T4].
    RangeOf {
        from: Box<Expr>,
        to: Box<Expr>,
        step: Option<Box<Expr>>,
        kind: RangeKind,
    },
    /// `x in r`: whether a value is in a range, `x` worked out first [T4].
    InRange {
        value: Box<Expr>,
        range: Box<Expr>,
    },
    /// The values a call gives a parameter that takes any number of them, as the
    /// list it sees (`min(a, b, c)` for `values: ..int`), worked out in order [C12].
    ListOf(Vec<Expr>),
    /// `random(in: r)` over a range that isn't two ints written in the call: one of
    /// its values, drawn from the world's seed [T4]. (`random(in: a..b)` stays
    /// [`ExprKind::Random`].)
    RandomIn(Box<Expr>),
    /// Already reported.
    Error,
}

/// Which way a range written out counts [T4].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RangeKind {
    /// `a..b`: up, both ends in.
    To,
    /// `a until b`: up, the end left out.
    Until,
    /// `a down_to b`: down, both ends in.
    DownTo,
}

/// What a map is asked by a key [A5].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapOp {
    /// `m[k]`: the value, if there is one.
    Get,
    /// `m.remove(k)`: the value taken out, if there was one.
    Remove,
    /// `m.contains(k)`.
    Contains,
}

/// What a map is asked of all of it [A5].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapAll {
    /// How many entries.
    Count,
    /// The keys, in the order their entries were added.
    Keys,
    /// The values, in that order.
    Values,
}

/// What a `string` can be asked [rung 13; C02]. Counts are in characters (Unicode
/// scalar values); searches compare bytes. Nothing here traps: a count past either
/// end clamps, and what may not be there is a `?`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StrOp {
    /// `s.starts_with(x)`: a `bool`.
    StartsWith,
    /// `s.after(x)`: the rest after `x` when `s` starts with it, else `none`.
    After,
    /// `s.ends_with(x)`: a `bool`.
    EndsWith,
    /// `s.before(x)`: the rest before `x` when `s` ends with it, else `none`.
    Before,
    /// `s.contains(x)`: whether `x` is anywhere in `s`.
    Contains,
    /// `s.length`: how many characters.
    Length,
    /// `s.trimmed`: without Unicode white space at either end.
    Trimmed,
    /// `s.first(n)`: the first `n` characters, all of `s` past its end, `""` for none.
    First,
    /// `s.last(n)`: the last `n` characters, likewise.
    Last,
    /// `s.split(by: x)`: the pieces between each `x`; each character when `x` is empty.
    Split,
    /// `s.lowercased`: `A` to `Z` as `a` to `z`; every other character as it is.
    Lowercased,
    /// `s.uppercased`: `a` to `z` as `A` to `Z`.
    Uppercased,
    /// Not written: a `Moment` (`s`) as it stands in text, `2026-11-20 14:05 UTC`
    /// [A8; dec:1871].
    MomentText,
    /// Not written: a time of day (`s`) as it stands in text, `20:00` [A8].
    ClockText,
    /// Not written: a float, or a quantity's number in its own unit (`s`), as it
    /// stands in text and strings, `3.5` (`patina_ir::strings::FLOAT_TEXT`) [the
    /// owner's decision, 2026-12-04].
    FloatText,
    /// Not written: a text's key, where only words can go (client code's label,
    /// screens-text-1 ask E6) [C11].
    TextKey,
    /// `s[i]` (written in brackets, not by name): the character at place `i`, from
    /// 0, as a one-character string; `none` outside the string [the owner's
    /// decision, 2026-12-05].
    At,
}

impl StrOp {
    /// Every one, in the order a message lists them.
    pub const ALL: [StrOp; 12] = [
        StrOp::Length,
        StrOp::Trimmed,
        StrOp::Lowercased,
        StrOp::Uppercased,
        StrOp::StartsWith,
        StrOp::EndsWith,
        StrOp::After,
        StrOp::Before,
        StrOp::Contains,
        StrOp::First,
        StrOp::Last,
        StrOp::Split,
    ];

    /// As it is written: `ends_with`.
    pub fn name(self) -> &'static str {
        match self {
            StrOp::StartsWith => "starts_with",
            StrOp::After => "after",
            StrOp::EndsWith => "ends_with",
            StrOp::Before => "before",
            StrOp::Contains => "contains",
            StrOp::Length => "length",
            StrOp::Trimmed => "trimmed",
            StrOp::First => "first",
            StrOp::Last => "last",
            StrOp::Split => "split",
            StrOp::Lowercased => "lowercased",
            StrOp::Uppercased => "uppercased",
            StrOp::MomentText
            | StrOp::ClockText
            | StrOp::FloatText
            | StrOp::TextKey
            | StrOp::At => "",
        }
    }

    pub fn of(name: &str) -> Option<StrOp> {
        StrOp::ALL.into_iter().find(|o| o.name() == name)
    }

    /// As an editor shows it: `let string.length: int`, `fn string.split(by:
    /// string) -> [string]`.
    pub fn signature(self) -> &'static str {
        match self {
            StrOp::Length => "let string.length: int",
            StrOp::Trimmed => "let string.trimmed: string",
            StrOp::Lowercased => "let string.lowercased: string",
            StrOp::Uppercased => "let string.uppercased: string",
            StrOp::StartsWith => "fn string.starts_with(x: string) -> bool",
            StrOp::EndsWith => "fn string.ends_with(x: string) -> bool",
            StrOp::After => "fn string.after(x: string) -> string?",
            StrOp::Before => "fn string.before(x: string) -> string?",
            StrOp::Contains => "fn string.contains(x: string) -> bool",
            StrOp::First => "fn string.first(n: int) -> string",
            StrOp::Last => "fn string.last(n: int) -> string",
            StrOp::Split => "fn string.split(by: string) -> [string]",
            StrOp::At => "string[i: int] -> string?",
            StrOp::MomentText | StrOp::ClockText | StrOp::FloatText | StrOp::TextKey => "",
        }
    }

    /// What it gives, as an editor's hover says it (`docs/limits.md`, Strings).
    pub fn doc(self) -> &'static str {
        match self {
            StrOp::Length => {
                "How many characters (Unicode scalar values): `\"Zoë\".length` is 3. It reads \
                 the whole string."
            }
            StrOp::Trimmed => "The string without white space (Unicode's) at either end.",
            StrOp::Lowercased => {
                "The string with `A` to `Z` as `a` to `z`. Only ASCII letters change: every \
                 other character stays as it is."
            }
            StrOp::Uppercased => {
                "The string with `a` to `z` as `A` to `Z`. Only ASCII letters change: every \
                 other character stays as it is."
            }
            StrOp::StartsWith => "Whether the string starts with `x`. `\"\"` starts every string.",
            StrOp::EndsWith => "Whether the string ends with `x`. `\"\"` ends every string.",
            StrOp::After => "The rest after `x` when the string starts with it, else `none`.",
            StrOp::Before => {
                "The rest before `x` when the string ends with it, else `none`: the mirror of \
                 `after`."
            }
            StrOp::Contains => "Whether `x` is anywhere in the string. `\"\"` is in every string.",
            StrOp::First => {
                "The first `n` characters: all of the string when it has fewer, `\"\"` when `n` \
                 is 0 or less."
            }
            StrOp::Last => {
                "The last `n` characters: all of the string when it has fewer, `\"\"` when `n` \
                 is 0 or less."
            }
            StrOp::Split => {
                "The pieces between each `by`, in order, empty ones kept: `\"a,,b\"` gives \
                 `[\"a\", \"\", \"b\"]`. Each character on its own when `by` is `\"\"`. A list as \
                 a query's: looped over, counted, kept in a `let`; not kept in a `var` or across \
                 a `wait`."
            }
            StrOp::At => {
                "The character at place `i`, counted from 0 in characters (Unicode scalar \
                 values), as a string of that one character: `\"Zoë\"[2]` is `\"ë\"`. `none` \
                 when `i` is outside the string."
            }
            StrOp::MomentText | StrOp::ClockText | StrOp::FloatText | StrOp::TextKey => "",
        }
    }

    /// Read as a value (`s.length`), not called.
    pub fn is_property(self) -> bool {
        matches!(
            self,
            StrOp::Length | StrOp::Trimmed | StrOp::Lowercased | StrOp::Uppercased
        )
    }

    /// Takes a count (`first(n)`), not a string.
    pub fn takes_count(self) -> bool {
        matches!(self, StrOp::First | StrOp::Last)
    }
}

/// Where a map [`ExprKind::MapAt`] asks is: a `var` local the run may change, or
/// any other map value, read [lang-core-2].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MapHome {
    Local(LocalId),
    Value(Box<Expr>),
}

/// A change [`ExprKind::ListEdit`] makes to a list [lang-core-2].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListEdit {
    /// `insert(v, at: i)`: `v` before item `i` (`i` up to the count).
    Insert,
    /// `remove(at: i)`: item `i` taken out.
    RemoveAt,
    /// `add(v)`: `v` after the last item.
    Push,
}

/// What a list can be asked [T3].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListFn {
    /// The first item, if there is one.
    First,
    /// The last.
    Last,
    /// The item whose key is greatest: the earlier of two alike, none of an empty
    /// list.
    MaxBy,
    /// The item whose key is least.
    MinBy,
    /// Whether the closure says yes for any item.
    Any,
    /// The items the closure says yes for, in their order.
    Filter,
    /// How many items the closure says yes for [A5's `count(test)`].
    CountIf,
    /// The list without one entity: what is near an entity is not the entity itself
    /// (`entity.nearby`) [T1].
    Others,
    /// Whether an item is `==` to the value given (worked out once): `arg`, with
    /// no closure (rung 12, decided A, 2026-11-16).
    Contains,
    /// The items in the order of the closure's key, least first; items with equal
    /// keys keep their order [T3; lang-core-2].
    SortBy,
    /// What the closure gives for each item, in order [lang-core-2].
    Map,
}

impl ListFn {
    /// As it is written: `max_by`.
    pub fn name(self) -> &'static str {
        match self {
            ListFn::First => "first",
            ListFn::Last => "last",
            ListFn::MaxBy => "max_by",
            ListFn::MinBy => "min_by",
            ListFn::Any => "any",
            ListFn::Filter => "filter",
            ListFn::CountIf => "count",
            ListFn::Others => "nearby",
            ListFn::Contains => "contains",
            ListFn::SortBy => "sort_by",
            ListFn::Map => "map",
        }
    }
}

/// What a query finds things by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QueryOf {
    /// A trait, by its index in the prelude's traits: things of any mod.
    Trait(u16),
    /// A unit of the mod, by its index.
    Unit(u16),
}

/// A node of a host's own in typed code: something its scripts write that only it
/// gives meaning (Manifold's `team`, the team a team kind's unit is on). The
/// host's dialect builds it and its backend lowers it; the core walks its `args` and
/// reads what its [`HostNode`] says of it, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HostExpr {
    /// Which of the host's nodes it is.
    pub node: &'static HostNode,
    /// The values it works on, worked out first, in order.
    pub args: Vec<Expr>,
    /// What it is about that no run works out (a property's name, a type's key, the
    /// backend's function it calls), in the order its node's docs give: the fixed
    /// values its lowering hands the backend.
    pub imm: Vec<HostImm>,
}

impl HostExpr {
    /// A node of kind `node` on values `args`, with no fixed values.
    pub fn new(node: &'static HostNode, args: Vec<Expr>) -> Self {
        HostExpr {
            node,
            args,
            imm: Vec::new(),
        }
    }

    /// Fixed value `i` as text, if it is.
    pub fn text(&self, i: usize) -> Option<&str> {
        match self.imm.get(i)? {
            HostImm::Text(s) => Some(s),
            HostImm::Int(_) => None,
        }
    }

    /// Fixed value `i` as a number, if it is.
    pub fn int(&self, i: usize) -> Option<u64> {
        match self.imm.get(i)? {
            HostImm::Int(n) => Some(*n),
            HostImm::Text(_) => None,
        }
    }
}

/// A fixed value of a host node ([`HostExpr::imm`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HostImm {
    Int(u64),
    Text(String),
}

/// What the core's passes need to know of a kind of host node ([`HostExpr`]). A
/// dialect declares each of its nodes as a `static` and builds them with it; its
/// backend tells them apart by [`HostNode::name`], and lowering makes the code
/// [`HostNode::lowering`] says.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct HostNode {
    /// Its name, one of the host's own: what the backend lowers it by.
    pub name: &'static str,
    /// How a message names a value of it, where the core says what code reads
    /// (`team`); `None` for one a message says `…` of.
    pub shown: Option<&'static str>,
    /// Whether its value, given its `args`' values, can't change while a run lasts
    /// (the entity a unit is on, the team it is on): a `wait until` reading it
    /// needn't watch it, and a loop whose condition reads only such values never
    /// ends unless its code changes one.
    pub steady: bool,
    /// The code a node of it lowers to ([`NodeLowering`]).
    pub lowering: NodeLowering,
    /// What of the host's a node of it reads, as a function's published effects
    /// name it (Manifold's `block`, for a property of the run's block): a function
    /// that reads it doesn't compute only, and one that writes a place of it
    /// ([`HostPlace`]) "changes its block". `None` for a node that reads only its
    /// values.
    pub reads: Option<&'static str>,
}

/// A place of the host's own that code assigns to (Manifold's `block.stage = 1`):
/// read and written through host nodes the host's backend lowers. Its dialect makes
/// it ([`crate::dialect::Dialect::place`]); the core reads its type and flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostPlace {
    /// The node a read of it is (`+=` reads it first), lowered as its
    /// [`HostNode::lowering`] says with [`Self::key`] as its one fixed value.
    pub read: &'static HostNode,
    /// The node a write of it is, its value the one arg.
    pub write: &'static HostNode,
    /// Which of the host's places it is (a property's name): both nodes' fixed
    /// value.
    pub key: crate::ty::Interned<String>,
    /// Its type.
    pub ty: Ty,
}

/// The code a host node lowers to: one of the computations the core knows, so
/// lowering reads what a node does, never its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeLowering {
    /// The lasting id of the run's carrier, with no code: the node is the carrier
    /// itself, read as another type (Manifold's `team`, the entity a team kind's
    /// unit is on, as a `Team`). It takes no values.
    CarrierId,
    /// An op of the host's own (`patina_ir::Inst::HostOp`), named the node's name:
    /// its fixed values as the op's, its args' values in, its type's values out.
    /// The host's backend lowers the op.
    Op,
    /// A call of the backend's function the node's first fixed value names (text):
    /// its args' values in, its type's values out. With `carrier_at`, the run's
    /// carrier (its handle and lasting id) goes in before arg `carrier_at`.
    Call { carrier_at: Option<u8> },
    /// Code the host's backend writes in place, through the lowering the backend
    /// gives (`patina_ir::lower::Names::inline`, a
    /// `patina_ir::inline::InlineLowering`): its args' values in, its type's values
    /// out, with no call. For what is worked out from values the core lays out but
    /// only the host reads (where a found handle's cell is). A backend that gives no
    /// lowering for it gets a trap.
    Inline,
}

// Written out, not derived: a derived `clone` is one function holding the temporaries
// of every variant (about 1.9 KiB a level in a debug build), and a typed body is
// cloned as deep as code nests (call K; `tests/review_depth.rs`). Here only the
// variants with nothing owned are cloned in place; every other is cloned in a
// function of its own, so a level costs this dispatch and the one variant it is.
impl Clone for ExprKind {
    fn clone(&self) -> Self {
        use ExprKind as K;
        match self {
            K::Int(n) => K::Int(*n),
            K::Float(b) => K::Float(*b),
            K::Bool(b) => K::Bool(*b),
            K::ModLoaded(id) => K::ModLoaded(id.clone()),
            K::EnumCase(e, c) => K::EnumCase(*e, *c),
            K::Local(id) => K::Local(*id),
            K::Var(i) => K::Var(*i),
            K::Setting(i) => K::Setting(*i),
            K::SelfEntity => K::SelfEntity,
            K::Host(h) => K::Host(h.clone()),
            K::Need(c) => K::Need(*c),
            K::NeedVar { unit, var } => K::NeedVar {
                unit: *unit,
                var: *var,
            },
            K::NeedSetting { unit, setting } => K::NeedSetting {
                unit: *unit,
                setting: *setting,
            },
            K::DataAll { kind } => K::DataAll { kind: *kind },
            K::DataRevision { kind } => K::DataRevision { kind: *kind },
            K::EmptyList => K::EmptyList,
            K::None => K::None,
            K::MapAll { op, var } => K::MapAll { op: *op, var: *var },
            K::EmptyMap => K::EmptyMap,
            K::Error => K::Error,
            K::Binary(..)
            | K::Unary(..)
            | K::BodyOf(_)
            | K::PlacedEntity(_)
            | K::RemoteRead { .. }
            | K::EnumName(_)
            | K::TraitName(_)
            | K::TraitNames(_)
            | K::Try(_)
            | K::ToInt(..)
            | K::Maths(..)
            | K::ToFloat(_)
            | K::Some(_)
            | K::There(_)
            | K::VecOp(..)
            | K::VecWith(..)
            | K::ScriptCall { .. }
            | K::ThingEntity(_)
            | K::ThingHandle(_)
            | K::ThingOn(..)
            | K::OwnThing { .. }
            | K::UnitOn(..)
            | K::Count(_)
            | K::ListDraw { .. }
            | K::AddUnit { .. }
            | K::ListAdd { .. }
            | K::ListAt { .. }
            | K::ListItem { .. }
            | K::ListSet { .. }
            | K::ListEdit { .. } => clone_nested(self),
            K::Str(_)
            | K::Asset(_)
            | K::Random { .. }
            | K::StrOp { .. }
            | K::Print { .. }
            | K::Interp(_)
            | K::Wait(_)
            | K::OldField(_)
            | K::StructLit { .. }
            | K::MapKey { .. }
            | K::MapAt { .. }
            | K::MapPut { .. }
            | K::MapAllOf { .. }
            | K::Query { .. } => clone_owned(self),
            K::ListFn { .. } => clone_list_fn(self),
            K::HostCall { .. }
            | K::Call { .. }
            | K::Start { .. }
            | K::RemoteCall { .. }
            | K::ConservedVar { .. }
            | K::ConservedHeld { .. } => clone_call(self),
            K::OptChain { .. }
            | K::Mint { .. }
            | K::OrElse { .. }
            | K::OrExit { .. }
            | K::OptOr { .. }
            | K::OptExit { .. }
            | K::Field { .. }
            | K::CaseValue { .. }
            | K::CaseIs { .. }
            | K::CaseField { .. }
            | K::Has { .. }
            | K::RangeOf { .. }
            | K::InRange { .. }
            | K::RandomIn(_)
            | K::ListOf(_)
            | K::MapOf(_)
            | K::Destroy(_)
            | K::TraitCall { .. }
            | K::ToTrait { .. } => clone_pair(self),
            K::Match { scrutinee, arms } => clone_match(scrutinee, arms),
            K::If { .. } => clone_branches(self),
        }
    }
}

/// [`ExprKind::clone`] for the variants that hold expressions and nothing else owned:
/// the ones code nests in (a sum, a `!`, an optional's value).
fn clone_nested(k: &ExprKind) -> ExprKind {
    use ExprKind as K;
    match k {
        K::Binary(op, a, b) => K::Binary(*op, a.clone(), b.clone()),
        K::Unary(op, x) => K::Unary(*op, x.clone()),
        K::BodyOf(x) => K::BodyOf(x.clone()),
        K::PlacedEntity(x) => K::PlacedEntity(x.clone()),
        K::EnumName(x) => K::EnumName(x.clone()),
        K::RemoteRead {
            entity,
            unit,
            member,
            setting,
        } => K::RemoteRead {
            entity: entity.clone(),
            unit: *unit,
            member: *member,
            setting: *setting,
        },
        K::TraitName(x) => K::TraitName(x.clone()),
        K::TraitNames(x) => K::TraitNames(x.clone()),
        K::Try(x) => K::Try(x.clone()),
        K::ToInt(mode, x) => K::ToInt(*mode, x.clone()),
        K::Maths(f, x) => K::Maths(*f, x.clone()),
        K::ToFloat(x) => K::ToFloat(x.clone()),
        K::Some(x) => K::Some(x.clone()),
        K::There(x) => K::There(x.clone()),
        K::VecOp(op, x) => K::VecOp(*op, x.clone()),
        K::VecWith(op, a, b) => K::VecWith(*op, a.clone(), b.clone()),
        K::ScriptCall { name, arg } => K::ScriptCall {
            name: name.clone(),
            arg: arg.clone(),
        },
        K::ThingEntity(x) => K::ThingEntity(x.clone()),
        K::ThingHandle(x) => K::ThingHandle(x.clone()),
        K::ThingOn(x, t) => K::ThingOn(x.clone(), *t),
        K::OwnThing { entity, offer } => K::OwnThing {
            entity: entity.clone(),
            offer: *offer,
        },
        K::UnitOn(x, c) => K::UnitOn(x.clone(), c.clone()),
        K::Count(x) => K::Count(x.clone()),
        K::ListDraw { list, index } => K::ListDraw {
            list: list.clone(),
            index: index.clone(),
        },
        K::AddUnit { entity, unit } => K::AddUnit {
            entity: entity.clone(),
            unit: *unit,
        },
        K::ListAdd { local, item } => K::ListAdd {
            local: *local,
            item: item.clone(),
        },
        K::ListAt { list, index } => K::ListAt {
            list: list.clone(),
            index: index.clone(),
        },
        K::ListItem { list, index } => K::ListItem {
            list: list.clone(),
            index: index.clone(),
        },
        K::ListSet {
            list,
            index,
            op,
            value,
        } => K::ListSet {
            list: list.clone(),
            index: index.clone(),
            op: *op,
            value: value.clone(),
        },
        K::ListEdit {
            edit,
            place,
            index,
            value,
        } => K::ListEdit {
            edit: *edit,
            place: *place,
            index: index.clone(),
            value: value.clone(),
        },
        _ => unreachable!("not one of these"),
    }
}

/// [`ExprKind::clone`] for the variants that own text, lists or other values.
fn clone_owned(k: &ExprKind) -> ExprKind {
    use ExprKind as K;
    match k {
        K::Str(s) => K::Str(s.clone()),
        K::Asset(s) => K::Asset(s.clone()),
        K::Random { low, high } => K::Random {
            low: low.clone(),
            high: high.clone(),
        },
        K::StrOp { op, s, arg } => K::StrOp {
            op: *op,
            s: s.clone(),
            arg: arg.clone(),
        },
        K::Print {
            level,
            text,
            memory,
        } => K::Print {
            level: *level,
            text: text.clone(),
            memory: *memory,
        },
        K::Interp(parts) => K::Interp(parts.clone()),
        K::Wait(w) => K::Wait(w.clone()),
        K::OldField(name) => K::OldField(name.clone()),
        K::StructLit { fields, order } => K::StructLit {
            fields: fields.clone(),
            order: order.clone(),
        },
        K::MapKey { op, var, key } => K::MapKey {
            op: *op,
            var: *var,
            key: key.clone(),
        },
        K::MapAt { op, home, key, or } => K::MapAt {
            op: *op,
            home: home.clone(),
            key: key.clone(),
            or: or.clone(),
        },
        K::MapPut { local, key, value } => K::MapPut {
            local: *local,
            key: key.clone(),
            value: value.clone(),
        },
        K::MapAllOf { op, map } => K::MapAllOf {
            op: *op,
            map: map.clone(),
        },
        K::Query { of, region } => K::Query {
            of: *of,
            region: region.clone(),
        },
        _ => unreachable!("not one of these"),
    }
}

/// [`ExprKind::clone`] for `match`. A level of nested `match`es holds only the arm's
/// value: the rest of each arm is cloned in a function of its own (a derived
/// `Vec<Arm>` clone held a whole `Arm` a level, and took nested matches past the
/// 1 MiB stack on Windows).
// The scrutinee is cloned as its box, so its value is made in the box's clone and
// not held here.
#[allow(clippy::borrowed_box)]
fn clone_match(scrutinee: &Box<Expr>, arms: &[Arm]) -> ExprKind {
    let mut cloned = Vec::with_capacity(arms.len());
    for a in arms {
        push_arm_but_value(&mut cloned, a);
        if let Some(v) = &a.value {
            cloned.last_mut().expect("pushed").value = Some(v.clone());
        }
    }
    ExprKind::Match {
        scrutinee: scrutinee.clone(),
        arms: cloned,
    }
}

/// An arm of a `match`, cloned but for its value (see [`clone_match`]).
#[inline(never)]
fn push_arm_but_value(out: &mut Vec<Arm>, a: &Arm) {
    out.push(Arm {
        pat: a.pat.clone(),
        binds: a.binds.clone(),
        guard: a.guard.clone(),
        stmts: a.stmts.clone(),
        value: None,
    });
}

/// [`ExprKind::clone`] for the calls.
fn clone_list_fn(k: &ExprKind) -> ExprKind {
    let ExprKind::ListFn {
        kind,
        list,
        param,
        arg,
    } = k
    else {
        unreachable!("`clone_list_fn` clones its own kind")
    };
    ExprKind::ListFn {
        kind: *kind,
        list: list.clone(),
        param: *param,
        arg: arg.clone(),
    }
}

fn clone_call(k: &ExprKind) -> ExprKind {
    use ExprKind as K;
    match k {
        K::HostCall {
            binding,
            receiver,
            args,
            missing,
        } => K::HostCall {
            binding: *binding,
            receiver: receiver.clone(),
            args: args.clone(),
            missing: missing.clone(),
        },
        K::Call {
            unit,
            func,
            qualified,
            args,
            fails,
            waits,
        } => K::Call {
            unit: *unit,
            func: *func,
            qualified: qualified.clone(),
            args: args.clone(),
            fails: *fails,
            waits: waits.clone(),
        },
        K::Start {
            unit,
            func,
            qualified,
            args,
            params,
        } => K::Start {
            unit: *unit,
            func: *func,
            qualified: qualified.clone(),
            args: args.clone(),
            params: params.clone(),
        },
        K::RemoteCall {
            entity,
            unit,
            func,
            qualified,
            args,
            fails,
            waits,
        } => K::RemoteCall {
            entity: entity.clone(),
            unit: *unit,
            func: *func,
            qualified: qualified.clone(),
            args: args.clone(),
            fails: *fails,
            waits: waits.clone(),
        },
        K::ConservedVar {
            op,
            var,
            name,
            args,
        } => K::ConservedVar {
            op: *op,
            var: *var,
            name: name.clone(),
            args: args.clone(),
        },
        K::ConservedHeld { op, target, args } => K::ConservedHeld {
            op: *op,
            target: target.clone(),
            args: args.clone(),
        },
        _ => unreachable!("not a call"),
    }
}

/// [`ExprKind::clone`] for the kinds made of two or three parts.
fn clone_pair(k: &ExprKind) -> ExprKind {
    use ExprKind as K;
    match k {
        K::OptChain { value, local, then } => K::OptChain {
            value: value.clone(),
            local: *local,
            then: then.clone(),
        },
        K::Mint {
            kind,
            count,
            reason,
        } => K::Mint {
            kind: *kind,
            count: count.clone(),
            reason: reason.clone(),
        },
        K::OrElse { value, default } => K::OrElse {
            value: value.clone(),
            default: default.clone(),
        },
        K::OrExit { value, exit } => K::OrExit {
            value: value.clone(),
            exit: exit.clone(),
        },
        K::OptOr { value, default } => K::OptOr {
            value: value.clone(),
            default: default.clone(),
        },
        K::OptExit { value, exit } => K::OptExit {
            value: value.clone(),
            exit: exit.clone(),
        },
        K::Field { base, index } => K::Field {
            base: base.clone(),
            index: *index,
        },
        K::CaseValue { case, args } => K::CaseValue {
            case: *case,
            args: args.clone(),
        },
        K::CaseIs { value, case } => K::CaseIs {
            value: value.clone(),
            case: *case,
        },
        K::CaseField { value, case, index } => K::CaseField {
            value: value.clone(),
            case: *case,
            index: *index,
        },
        K::Has { value, with } => K::Has {
            value: value.clone(),
            with: with.clone(),
        },
        K::RangeOf {
            from,
            to,
            step,
            kind,
        } => K::RangeOf {
            from: from.clone(),
            to: to.clone(),
            step: step.clone(),
            kind: *kind,
        },
        K::InRange { value, range } => K::InRange {
            value: value.clone(),
            range: range.clone(),
        },
        K::RandomIn(r) => K::RandomIn(r.clone()),
        K::ListOf(items) => K::ListOf(items.clone()),
        K::MapOf(entries) => K::MapOf(entries.clone()),
        K::Destroy(v) => K::Destroy(v.clone()),
        K::ToTrait { value, name } => K::ToTrait {
            value: value.clone(),
            name: name.clone(),
        },
        K::TraitCall {
            thing,
            trait_id,
            method,
            name,
            args,
            fails,
            forward,
        } => K::TraitCall {
            thing: thing.clone(),
            trait_id: *trait_id,
            method: *method,
            name: name.clone(),
            args: args.clone(),
            fails: *fails,
            forward: *forward,
        },
        _ => unreachable!("not one of these"),
    }
}

/// [`ExprKind::clone`] for `if` as a value.
fn clone_branches(k: &ExprKind) -> ExprKind {
    use ExprKind as K;
    match k {
        K::If {
            cond,
            then,
            then_value,
            otherwise,
            else_value,
        } => K::If {
            cond: cond.clone(),
            then: then.clone(),
            then_value: then_value.clone(),
            otherwise: otherwise.clone(),
            else_value: else_value.clone(),
        },
        _ => unreachable!("not an `if`"),
    }
}

/// What is computed from a place (`Vec3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VecOp {
    /// `v.length`: how long it is.
    Length,
    /// `v.normal`: the same direction, one metre long (none long when it is zero).
    Normal,
}

/// A Vec3 with another [K14; base-lib-4].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VecWith {
    /// `v.dot(w)`: the sum of their coordinates' products, a plain number.
    Dot,
    /// `v.without(along: w)`: `v` less its part along `w` (all of `v` when `w` is
    /// zero): a swing that doesn't stretch a rope.
    Without,
}

/// A maths function of the language [P7]. Each compiles to a port of the engine's
/// deterministic version (`manifold-det`, libm's), generated into the module, so every
/// host computes the same bits; none is a std transcendental.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Maths {
    /// `sin(angle)`: the sine of an angle, a plain number.
    Sin,
    /// `cos(angle)`: its cosine.
    Cos,
    /// `tan(angle)`: its tangent.
    Tan,
    /// `asin(x)`: the angle whose sine is `x`.
    Asin,
    /// `acos(x)`: the angle whose cosine is `x`.
    Acos,
    /// `atan(x)`: the angle whose tangent is `x`.
    Atan,
    /// `atan2(y, x)`: the angle of the point (x, y) from the x axis.
    Atan2,
    /// `exp(x)`: e to the `x`.
    Exp,
    /// `ln(x)`: the natural logarithm.
    Ln,
    /// `pow(x, y)`: `x` to the `y`.
    Pow,
    /// `sqrt(x)`: the square root.
    Sqrt,
}

/// How `round`, `floor` and `ceil` make a whole number [B8].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoundMode {
    /// To the nearest, halves away from zero.
    Nearest,
    /// Down, towards minus infinity.
    Floor,
    /// Up, towards plus infinity.
    Ceil,
}

/// A piece of interpolated text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InterpPart {
    Lit(String),
    Value(Expr),
}

/// A `wait`, with the name of its site: the function's wait sites are named by their
/// source text, so an edit elsewhere keeps them [M4].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Wait {
    pub kind: WaitKind,
    /// `wait 7s`, `wait first`.
    pub site: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WaitKind {
    /// `wait 7s`.
    Time(Expr),
    /// `wait until c`: rechecked when what it reads changes, if that is only its
    /// unit's state ([`watched_reads`]); every tick if not [I5].
    Until(Expr),
    /// `wait first { … }`: the first arm that happens wins; the others are cancelled
    /// [O4].
    First(Vec<RaceArm>),
    /// `wait mover.arrived`, `wait foe.Health.died`: an event about an entity, its
    /// values given back [T6; lang-core-3 I4c].
    Event(Box<EventWait>),
    /// A host job waited for: the call (a `HostCall`) of a member the profile's
    /// lowering says is a `job` ([`patina_host::lowering::MemberLowering::job`]),
    /// started when the wait starts, its result or its failure (the member's
    /// `fails`) given back when the host says it is done. A host's dialect builds
    /// it ([`crate::dialect::Dialect::wait_for`]): Manifold's world edits,
    /// `wait world.fill(area, with: @kind)` [B6; world-fill].
    Job(Box<Expr>),
}

/// An event a call waits on (`wait e`, or an arm `e => …` of `wait first`) [T6;
/// lang-core-3 I4c].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EventWait {
    /// The entity it is about, worked out when the wait starts: `None` for the
    /// body's own.
    pub on: Option<Expr>,
    /// Its name to the engine, whose key it waits on: a raise's full key
    /// (`game:hinge.opened`) or an entity event's binding (`Entity.path_done`).
    pub name: String,
    /// What it is to the mod, which names the code that reads it:
    /// `game:hinge.opened`, `PathFollower.arrived`.
    pub decoder: String,
    /// Its values, in order (none for `arrived`).
    pub values: Vec<Ty>,
    /// `at_most:`: how long it waits at most.
    pub limit: Option<Expr>,
}

/// An arm of `wait first`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RaceArm {
    pub trigger: Trigger,
    pub stmts: Vec<Stmt>,
    pub value: Option<Expr>,
}

/// Whether a `wait first` has a call written before another of its arms. Such a call
/// wins a tie with the arm after it, so the race keeps each call's place and resumes
/// it before it knows whether it lost; a race whose one call is its last arm has
/// nothing to keep but when that call is due.
pub fn race_of_calls(arms: &[RaceArm]) -> bool {
    let first = arms
        .iter()
        .position(|a| matches!(a.trigger, Trigger::Call(_)));
    first.is_some_and(|i| i + 1 < arms.len())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// `7s =>`.
    Time(Expr),
    /// `until c =>`.
    Until(Expr),
    /// `run() =>`: a call to a function that waits; it wins when it returns.
    Call(Expr),
    /// `foe.died =>`: an event; it wins when it comes [I4c].
    Event(Box<EventWait>),
}

/// What a conserved amount does (decisions: things that can't be copied, O7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConservedUse {
    /// `into.merge(other)`: `other` joins `into`.
    Merge,
    /// `from.split(n)`: `n` of it in flight; fails `.not_enough` or `.busy`.
    Split,
    /// `x.burn(reason: …)`: it ends.
    Burn,
    /// `x.value`: how much.
    Value,
}

/// A match arm's pattern.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pat {
    /// `coins: Coins =>`: the success, bound to a local.
    Ok(Option<LocalId>),
    /// `.not_enough =>`: a failure's case.
    Case(u16),
    /// `.end(why) =>`: a case of an enum whose cases carry values, with a local
    /// for each value the arm names (none for one it skips with `_`) [A3].
    CaseOf {
        case: u16,
        binds: Vec<Option<LocalId>>,
    },
    /// The host's narrowed handle, matched on a carrier (Manifold's `Player =>`,
    /// `who: Player =>`: the entity is a player's body) [F2]: the pattern the
    /// profile declares with its narrowed handle and the entry that tests for it
    /// (`types.narrow`). The local is the narrowed value, when the arm names it.
    Narrowed(Option<LocalId>),
    /// Any value, the whole of it given to the local when there is one: `n =>`,
    /// `e: Entity =>`, `Entity with Effects =>`, and an arm whose pattern is a
    /// literal (`3 =>`), whose test is then its guard [C18].
    Bind(Option<LocalId>),
    /// `none =>`: the value matched on, which may be none, isn't there [dec:235].
    None,
    /// `else =>`.
    Else,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Arm {
    pub pat: Pat,
    /// The names a pattern's nested values give (`x` in `.wrap(.inner(x))`), set
    /// once its own case matched and before its guard is read: `let`s of
    /// [`ExprKind::CaseField`]s [C18].
    pub binds: Vec<Stmt>,
    /// `where cond`: the arm is taken only when its pattern matches and this holds.
    /// A literal's or a nested pattern's test comes first, joined by `&&` [C18].
    pub guard: Option<Expr>,
    pub stmts: Vec<Stmt>,
    /// The arm's value, when the match gives one.
    pub value: Option<Expr>,
}

/// Something that can be assigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Local(LocalId),
    Var(usize),
    /// A place of the host's own ([`HostPlace`]): Manifold's `block.stage = …`.
    Host(HostPlace),
}

// `Clone` by hand, below: a statement nests once a level of the code, and a body is
// copied whole (`TypedBody::shifted`), so a level of the copy must stay small (call
// K), as an expression's does.
#[derive(Debug, PartialEq, Eq, Hash)]
pub enum Stmt {
    Let {
        local: LocalId,
        init: Expr,
        range: TextRange,
    },
    Assign {
        place: Place,
        /// `+=` is `Some(Add)`.
        op: Option<BinOp>,
        value: Expr,
        range: TextRange,
    },
    If {
        cond: Expr,
        then: Vec<Stmt>,
        otherwise: Vec<Stmt>,
        range: TextRange,
    },
    Expr(Expr),
    /// `emit opened`: an event of the body's own unit, by its index.
    Emit {
        event: usize,
        name: String,
        /// A `pub event`: other mods hear it too.
        public: bool,
        /// The values it carries, in the event's order.
        args: Vec<Expr>,
        range: TextRange,
    },
    Return {
        value: Option<Expr>,
        range: TextRange,
    },
    /// `fail .reason`: the function fails with case `case` of its error, and the
    /// values the case carries, when its error's cases carry some [A3].
    Fail {
        case: u16,
        values: Vec<Expr>,
        range: TextRange,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
        /// What runs after the body and at a `continue`, before the condition is
        /// read again: a range's count going up (`for i in a..b`, T4). Empty for a
        /// `while` written as one.
        step: Vec<Stmt>,
        range: TextRange,
    },
    /// `break`: out of the loop it is in [M8].
    Break {
        range: TextRange,
    },
    /// `continue`: on to the loop's next turn [M8].
    Continue {
        range: TextRange,
    },
    /// `for n in [3, 2, 1]`: over a list written out.
    For {
        local: LocalId,
        items: Vec<Expr>,
        body: Vec<Stmt>,
        range: TextRange,
    },
    /// `for thing in world.all(Freezable)`: over a list, as it was when the loop
    /// started [M8].
    ForIn {
        local: LocalId,
        list: Expr,
        body: Vec<Stmt>,
        range: TextRange,
    },
    /// `listings[id] = value`: an entry added to the map in var `var`, or put in
    /// place of what its key held [A5].
    MapSet {
        var: usize,
        // Boxed: a statement is as wide as its widest kind, and two values side by
        // side would widen every one (call K).
        key: Box<Expr>,
        value: Expr,
        range: TextRange,
    },
    /// `for id, listing in listings`: each entry of the map in var `var`, as the
    /// map was when the loop began, in the order they were added [A5].
    ForMap {
        key: LocalId,
        value: LocalId,
        var: usize,
        body: Vec<Stmt>,
        range: TextRange,
    },
    /// `for k, v in m` over a map that is not read through its unit var:
    /// each entry as the map was when the loop began [A5; lang-core-2].
    ForMapAt {
        key: LocalId,
        value: LocalId,
        map: Expr,
        body: Vec<Stmt>,
        range: TextRange,
    },
    /// `defer { … }` [H5].
    Defer {
        body: Vec<Stmt>,
        range: TextRange,
    },
    /// `if let x = value { … } else { … }` [F1].
    IfLet {
        local: LocalId,
        value: Expr,
        /// The units the value must have (`if let t: Entity with Effects`),
        /// by name [F2].
        with: Vec<String>,
        then: Vec<Stmt>,
        otherwise: Vec<Stmt>,
        range: TextRange,
    },
    /// A context block of the host's (`server { … }` in Manifold's predicted code,
    /// which runs only on the server [P2]), by its word: the profile's context
    /// says where its code runs and what lowering calls around it.
    Context {
        context: String,
        body: Vec<Stmt>,
        range: TextRange,
    },
}

impl Clone for Stmt {
    /// A small step a level: each statement that nests is copied by a function of
    /// its own, out of line, so a level's frame holds only what that kind needs.
    fn clone(&self) -> Self {
        match self {
            Stmt::If { .. } => clone_if(self),
            Stmt::IfLet { .. } => clone_if_let(self),
            Stmt::While { .. } => clone_while(self),
            Stmt::For { .. } | Stmt::ForIn { .. } | Stmt::ForMap { .. } | Stmt::ForMapAt { .. } => {
                clone_for(self)
            }
            Stmt::Defer { .. } | Stmt::Context { .. } => clone_block(self),
            _ => clone_flat(self),
        }
    }
}

/// [`Stmt::clone`] for `if`.
#[inline(never)]
fn clone_if(s: &Stmt) -> Stmt {
    let Stmt::If {
        cond,
        then,
        otherwise,
        range,
    } = s
    else {
        unreachable!("`clone_if` copies an `if`")
    };
    Stmt::If {
        cond: cond.clone(),
        then: then.clone(),
        otherwise: otherwise.clone(),
        range: *range,
    }
}

/// [`Stmt::clone`] for `if let`.
#[inline(never)]
fn clone_if_let(s: &Stmt) -> Stmt {
    let Stmt::IfLet {
        local,
        value,
        with,
        then,
        otherwise,
        range,
    } = s
    else {
        unreachable!("`clone_if_let` copies an `if let`")
    };
    Stmt::IfLet {
        local: *local,
        value: value.clone(),
        with: with.clone(),
        then: then.clone(),
        otherwise: otherwise.clone(),
        range: *range,
    }
}

/// [`Stmt::clone`] for `while`.
#[inline(never)]
fn clone_while(s: &Stmt) -> Stmt {
    let Stmt::While {
        cond,
        body,
        step,
        range,
    } = s
    else {
        unreachable!("`clone_while` copies a `while`")
    };
    Stmt::While {
        cond: cond.clone(),
        body: body.clone(),
        step: step.clone(),
        range: *range,
    }
}

/// [`Stmt::clone`] for the three loops over things.
#[inline(never)]
fn clone_for(s: &Stmt) -> Stmt {
    match s {
        Stmt::For {
            local,
            items,
            body,
            range,
        } => Stmt::For {
            local: *local,
            items: items.clone(),
            body: body.clone(),
            range: *range,
        },
        Stmt::ForIn {
            local,
            list,
            body,
            range,
        } => Stmt::ForIn {
            local: *local,
            list: list.clone(),
            body: body.clone(),
            range: *range,
        },
        Stmt::ForMap {
            key,
            value,
            var,
            body,
            range,
        } => Stmt::ForMap {
            key: *key,
            value: *value,
            var: *var,
            body: body.clone(),
            range: *range,
        },
        Stmt::ForMapAt {
            key,
            value,
            map,
            body,
            range,
        } => Stmt::ForMapAt {
            key: *key,
            value: *value,
            map: map.clone(),
            body: body.clone(),
            range: *range,
        },
        _ => unreachable!("`clone_for` copies a loop over things"),
    }
}

/// [`Stmt::clone`] for `defer` and `server`.
#[inline(never)]
fn clone_block(s: &Stmt) -> Stmt {
    match s {
        Stmt::Defer { body, range } => Stmt::Defer {
            body: body.clone(),
            range: *range,
        },
        Stmt::Context {
            context,
            body,
            range,
        } => Stmt::Context {
            context: context.clone(),
            body: body.clone(),
            range: *range,
        },
        _ => unreachable!("`clone_block` copies a `defer` or a context block"),
    }
}

/// [`Stmt::clone`] for the statements that hold no statements.
#[inline(never)]
fn clone_flat(s: &Stmt) -> Stmt {
    match s {
        Stmt::Let { local, init, range } => Stmt::Let {
            local: *local,
            init: init.clone(),
            range: *range,
        },
        Stmt::Assign {
            place,
            op,
            value,
            range,
        } => Stmt::Assign {
            place: *place,
            op: *op,
            value: value.clone(),
            range: *range,
        },
        Stmt::Expr(e) => Stmt::Expr(e.clone()),
        Stmt::Emit {
            event,
            name,
            public,
            args,
            range,
        } => Stmt::Emit {
            event: *event,
            name: name.clone(),
            public: *public,
            args: args.clone(),
            range: *range,
        },
        Stmt::Return { value, range } => Stmt::Return {
            value: value.clone(),
            range: *range,
        },
        Stmt::Fail {
            case,
            values,
            range,
        } => Stmt::Fail {
            case: *case,
            values: values.clone(),
            range: *range,
        },
        Stmt::Break { range } => Stmt::Break { range: *range },
        Stmt::Continue { range } => Stmt::Continue { range: *range },
        Stmt::MapSet {
            var,
            key,
            value,
            range,
        } => Stmt::MapSet {
            var: *var,
            key: key.clone(),
            value: value.clone(),
            range: *range,
        },
        _ => unreachable!("`clone_flat` copies a statement that holds none"),
    }
}

impl Stmt {
    pub fn range(&self) -> TextRange {
        match self {
            Stmt::Let { range, .. }
            | Stmt::Assign { range, .. }
            | Stmt::If { range, .. }
            | Stmt::Emit { range, .. }
            | Stmt::Fail { range, .. }
            | Stmt::While { range, .. }
            | Stmt::For { range, .. }
            | Stmt::ForIn { range, .. }
            | Stmt::Defer { range, .. }
            | Stmt::IfLet { range, .. }
            | Stmt::Context { range, .. }
            | Stmt::MapSet { range, .. }
            | Stmt::ForMap { range, .. }
            | Stmt::ForMapAt { range, .. }
            | Stmt::Break { range }
            | Stmt::Continue { range }
            | Stmt::Return { range, .. } => *range,
            Stmt::Expr(e) => e.range,
        }
    }
}

/// What a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BodyKind {
    /// A handler: run by an event.
    Handler,
    /// A function: called.
    Fn,
    /// A unit's `upgrade(old)`: run once per saved copy from an older
    /// release, with no world [O5].
    Upgrade,
}

/// A checked handler or function body.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TypedBody {
    /// `Counter.use`, `Hinge.toggle`.
    pub qualified: String,
    pub unit: String,
    /// The unit's index in the mod.
    pub unit_index: u16,
    pub kind: BodyKind,
    /// The handler's event (empty for a function).
    pub event: String,
    pub locals: Vec<Local>,
    /// The parameters, in order (locals too).
    pub params: Vec<LocalId>,
    /// What a function gives back.
    pub ret: Ty,
    /// What it fails with, when it can fail [A1].
    pub fails: Option<Ty>,
    pub stmts: Vec<Stmt>,
    /// The body's `{ … }` range.
    pub range: TextRange,
    /// The header's range (its first keyword to its parameters).
    pub header: TextRange,
}

/// Hand each direct child of `e` to `ex` (an expression) or `st` (a list of
/// statements), in source order.
///
/// Every kind is listed, with no arm for "the rest": a new kind does not compile
/// until it says here what it holds. Every pass over typed code that asks "what does
/// this code do anywhere inside it" (the predicted pass, the upgrade rules, the
/// compute-only rules) goes through here, so none can miss a place code stands, as
/// the upgrade rules once missed the default of a `??`.
pub fn children<'e>(e: &'e Expr, ex: &mut dyn FnMut(&'e Expr), st: &mut dyn FnMut(&'e [Stmt])) {
    match &e.kind {
        ExprKind::Host(h) => h.args.iter().for_each(ex),
        ExprKind::Binary(_, a, b) => {
            ex(a);
            ex(b);
        }
        ExprKind::Unary(_, a)
        | ExprKind::BodyOf(a)
        | ExprKind::PlacedEntity(a)
        | ExprKind::RemoteRead { entity: a, .. }
        | ExprKind::EnumName(a)
        | ExprKind::TraitName(a)
        | ExprKind::TraitNames(a)
        | ExprKind::Try(a)
        | ExprKind::ToInt(_, a)
        | ExprKind::ToFloat(a)
        | ExprKind::ThingEntity(a)
        | ExprKind::ThingHandle(a)
        | ExprKind::ThingOn(a, _)
        | ExprKind::OwnThing { entity: a, .. }
        | ExprKind::UnitOn(a, _)
        | ExprKind::Count(a)
        | ExprKind::Some(a)
        | ExprKind::There(a)
        | ExprKind::MapKey { key: a, .. } => ex(a),
        ExprKind::Maths(_, xs) => xs.iter().for_each(&mut *ex),
        ExprKind::ListFn { list, arg, .. } => {
            ex(list);
            if let Some(a) = arg {
                ex(a);
            }
        }
        ExprKind::ListDraw { list, index } => {
            ex(list);
            ex(index);
        }
        ExprKind::Query {
            region: Some((within, of)),
            ..
        } => {
            ex(within);
            ex(of);
        }
        ExprKind::Query { region: None, .. } => {}
        ExprKind::TraitCall { thing, args, .. } => {
            ex(thing);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::ListAdd { item, .. } => ex(item),
        ExprKind::ListAt { list, index } | ExprKind::ListItem { list, index } => {
            ex(list);
            ex(index);
        }
        ExprKind::MapAt { home, key, or, .. } => {
            if let MapHome::Value(m) = home {
                ex(m);
            }
            ex(key);
            if let Some(d) = or {
                ex(d);
            }
        }
        ExprKind::MapPut { key, value, .. } => {
            ex(key);
            ex(value);
        }
        ExprKind::MapAllOf { map, .. } => ex(map),
        ExprKind::ListSet {
            list, index, value, ..
        } => {
            ex(list);
            ex(index);
            ex(value);
        }
        ExprKind::ListEdit { index, value, .. } => {
            if let Some(i) = index {
                ex(i);
            }
            if let Some(v) = value {
                ex(v);
            }
        }
        ExprKind::CaseIs { value, .. }
        | ExprKind::CaseField { value, .. }
        | ExprKind::Has { value, .. }
        | ExprKind::RandomIn(value) => ex(value),
        ExprKind::RangeOf { from, to, step, .. } => {
            ex(from);
            ex(to);
            if let Some(s) = step {
                ex(s);
            }
        }
        ExprKind::InRange { value, range } => {
            ex(value);
            ex(range);
        }
        ExprKind::HostCall { receiver, args, .. } => {
            ex(receiver);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::Call { args, .. }
        | ExprKind::Start { args, .. }
        | ExprKind::ConservedVar { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::CaseValue { args, .. }
        | ExprKind::ListOf(args) => args.iter().for_each(&mut *ex),
        ExprKind::MapOf(entries) => {
            for (k, v) in entries {
                ex(k);
                ex(v);
            }
        }
        ExprKind::Destroy(v) => ex(v),
        ExprKind::Field { base: a, .. }
        | ExprKind::VecOp(_, a)
        | ExprKind::ToTrait { value: a, .. } => ex(a),
        ExprKind::RemoteCall { entity, args, .. } => {
            ex(entity);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::VecWith(_, a, b) | ExprKind::ScriptCall { name: a, arg: b } => {
            ex(a);
            ex(b);
        }
        ExprKind::AddUnit { entity, .. } => ex(entity),
        ExprKind::Print { text, .. } => ex(text),
        ExprKind::StrOp { s, arg, .. } => {
            ex(s);
            if let Some(a) = arg {
                ex(a);
            }
        }
        ExprKind::ConservedHeld { target, args, .. } => {
            ex(target);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::Mint { count, reason, .. } => {
            ex(count);
            ex(reason);
        }
        ExprKind::Random { low, high } => {
            ex(low);
            ex(high);
        }
        ExprKind::OptChain { value, then, .. } => {
            ex(value);
            ex(then);
        }
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(v) = p {
                    ex(v);
                }
            }
        }
        ExprKind::OrElse { value, default } | ExprKind::OptOr { value, default } => {
            ex(value);
            ex(default);
        }
        ExprKind::OrExit { value, exit } | ExprKind::OptExit { value, exit } => {
            ex(value);
            st(std::slice::from_ref(exit));
        }
        ExprKind::Match { scrutinee, arms } => {
            ex(scrutinee);
            for a in arms {
                st(&a.binds);
                if let Some(g) = &a.guard {
                    ex(g);
                }
                st(&a.stmts);
                if let Some(v) = &a.value {
                    ex(v);
                }
            }
        }
        ExprKind::If {
            cond,
            then,
            then_value,
            otherwise,
            else_value,
        } => {
            ex(cond);
            st(then);
            ex(then_value);
            st(otherwise);
            ex(else_value);
        }
        ExprKind::Wait(w) => match &w.kind {
            WaitKind::Time(x) | WaitKind::Until(x) => ex(x),
            WaitKind::Job(call) => ex(call),
            WaitKind::Event(ev) => {
                ev.on.iter().chain(&ev.limit).for_each(&mut *ex);
            }
            WaitKind::First(arms) => {
                for a in arms {
                    match &a.trigger {
                        Trigger::Time(x) | Trigger::Until(x) | Trigger::Call(x) => ex(x),
                        Trigger::Event(ev) => ev.on.iter().for_each(&mut *ex),
                    }
                    st(&a.stmts);
                    if let Some(v) = &a.value {
                        ex(v);
                    }
                }
            }
        },
        // What holds no code.
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::ModLoaded(_)
        | ExprKind::Str(_)
        | ExprKind::Asset(_)
        | ExprKind::EnumCase(..)
        | ExprKind::Local(_)
        | ExprKind::Var(_)
        | ExprKind::Setting(_)
        | ExprKind::SelfEntity
        | ExprKind::DataAll { .. }
        | ExprKind::DataRevision { .. }
        | ExprKind::EmptyList
        | ExprKind::Need(_)
        | ExprKind::NeedVar { .. }
        | ExprKind::NeedSetting { .. }
        | ExprKind::None
        | ExprKind::OldField(_)
        | ExprKind::MapAll { .. }
        | ExprKind::EmptyMap
        | ExprKind::Error => {}
    }
}

/// What a `wait until`'s condition reads that can change while its call waits
/// [I5]: its unit's own vars and settings, by index. Only a run changes
/// them, and the engine says when one has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Watched {
    pub vars: std::collections::BTreeSet<usize>,
    pub settings: std::collections::BTreeSet<usize>,
}

/// [`Watched`] of a `wait until`'s condition, or `None` when it reads anything
/// else that can change while its call waits: a call, the clock, the world,
/// another entity, a block, data, a conserved amount or an item stack (each kept
/// apart from its unit's state). Such a condition is checked every tick
/// (dec:502-505). A local or a constant can't change while the call waits: only
/// its own code sets one. A condition that reads nothing that can change is
/// `None` too: it is checked every tick, as before.
///
/// The kinds that read nothing else are listed; any other kind, a new one
/// included, makes the condition one checked every tick.
pub fn watched_reads(e: &Expr) -> Option<Watched> {
    fn visit(e: &Expr, w: &mut Watched, ok: &mut bool) {
        use ExprKind as K;
        if !*ok {
            return;
        }
        match &e.kind {
            K::Var(i) if kept_with_vars(e.ty) => {
                w.vars.insert(*i);
            }
            K::Setting(i) => {
                w.settings.insert(*i);
            }
            K::MapKey {
                op: MapOp::Get | MapOp::Contains,
                var,
                ..
            }
            | K::MapAll { var, .. }
                if kept_with_vars(e.ty) =>
            {
                w.vars.insert(*var);
            }
            // A host's node that can't change while a run lasts, its values aside.
            K::Host(h) if h.node.steady => {}
            K::Int(_)
            | K::Float(_)
            | K::Bool(_)
            | K::ModLoaded(_)
            | K::Str(_)
            | K::Asset(_)
            | K::EnumCase(..)
            | K::Local(_)
            | K::None
            | K::EmptyList
            | K::EmptyMap
            | K::SelfEntity
            | K::Binary(..)
            | K::Unary(..)
            | K::EnumName(_)
            | K::TraitName(_)
            | K::TraitNames(_)
            | K::ToInt(..)
            | K::Maths(..)
            | K::ToFloat(_)
            | K::Count(_)
            | K::Some(_)
            | K::There(_)
            | K::Field { .. }
            | K::VecOp(..)
            | K::VecWith(..)
            | K::StrOp { .. }
            | K::Interp(_)
            | K::OptOr { .. }
            | K::CaseIs { .. }
            | K::CaseField { .. }
            | K::RangeOf { .. }
            | K::InRange { .. }
            | K::ListAt { .. }
            | K::ListItem { .. }
            | K::ListOf(_)
            | K::ListFn { .. }
            | K::MapAt { .. }
            | K::MapAllOf { .. }
            | K::StructLit { .. }
            | K::CaseValue { .. }
            | K::OptChain { .. }
            | K::If { .. } => {}
            _ => {
                *ok = false;
                return;
            }
        }
        let mut stmts = false;
        children(e, &mut |c| visit(c, w, ok), &mut |s| stmts |= !s.is_empty());
        // Code in an `if`'s branches: anything could be there.
        if stmts {
            *ok = false;
        }
    }
    let mut w = Watched::default();
    let mut ok = true;
    visit(e, &mut w, &mut ok);
    (ok && (!w.vars.is_empty() || !w.settings.is_empty())).then_some(w)
}

/// Whether a value of this type is kept with its unit's vars: not a
/// conserved amount or an item stack, which are kept apart [A6, O7].
fn kept_with_vars(t: Ty) -> bool {
    match t {
        Ty::Conserved(_) => false,
        Ty::Opt(i) | Ty::List(i) => kept_with_vars(*i),
        Ty::Map(kv) => kept_with_vars(kv.0) && kept_with_vars(kv.1),
        Ty::Struct(s) => s.fields.iter().all(|(_, t)| kept_with_vars(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .all(|(_, fs)| fs.iter().all(|(_, t)| kept_with_vars(*t))),
        t => !t.is_unique(),
    }
}

/// [`children`] for a statement.
pub fn stmt_children<'s>(
    s: &'s Stmt,
    ex: &mut dyn FnMut(&'s Expr),
    st: &mut dyn FnMut(&'s [Stmt]),
) {
    match s {
        Stmt::Let { init: e, .. } | Stmt::Assign { value: e, .. } | Stmt::Expr(e) => ex(e),
        Stmt::If {
            cond,
            then,
            otherwise,
            ..
        } => {
            ex(cond);
            st(then);
            st(otherwise);
        }
        Stmt::IfLet {
            value,
            then,
            otherwise,
            ..
        } => {
            ex(value);
            st(then);
            st(otherwise);
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                ex(v);
            }
        }
        Stmt::While {
            cond, body, step, ..
        } => {
            ex(cond);
            st(body);
            st(step);
        }
        Stmt::For { items, body, .. } => {
            items.iter().for_each(&mut *ex);
            st(body);
        }
        Stmt::ForIn { list, body, .. }
        | Stmt::ForMapAt {
            map: list, body, ..
        } => {
            ex(list);
            st(body);
        }
        Stmt::MapSet { key, value, .. } => {
            ex(key);
            ex(value);
        }
        Stmt::ForMap { body, .. } | Stmt::Defer { body, .. } | Stmt::Context { body, .. } => {
            st(body)
        }
        Stmt::Emit { args, .. } | Stmt::Fail { values: args, .. } => args.iter().for_each(ex),
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

/// A statement or an expression of typed code, as [`walk`] meets it.
#[derive(Clone, Copy)]
pub enum Node<'s> {
    Stmt(&'s Stmt),
    Expr(&'s Expr),
}

/// Whether `stmts` wait for an event (or a job's end): alone, or as an arm of
/// `wait first`. A backend's lowering of a race over calls then drops the events
/// the calls paused on when it resolves [I4c] (`patina_ir::lower::Names::event_waits`).
pub fn waits_for_event(stmts: &[Stmt]) -> bool {
    let mut found = false;
    walk(stmts, &mut |n| {
        if let Node::Expr(e) = n
            && let ExprKind::Wait(w) = &e.kind
        {
            found |= match &w.kind {
                WaitKind::Event(_) | WaitKind::Job(_) => true,
                WaitKind::First(arms) => {
                    arms.iter().any(|a| matches!(a.trigger, Trigger::Event(_)))
                }
                _ => false,
            };
        }
        !found
    });
    found
}

/// The local or var of the unit's own that `n` itself changes: an assignment, or a
/// change to a list, a map or an amount where it is kept (`xs.add(1)`,
/// `m.remove(k)`, `purse.merge(c)`). What a call it makes changes is not in it.
pub fn changes(n: &Node<'_>) -> Option<Place> {
    let e = match n {
        Node::Stmt(Stmt::Assign { place, .. }) => return Some(*place),
        Node::Stmt(Stmt::MapSet { var, .. }) => return Some(Place::Var(*var)),
        Node::Stmt(_) => return None,
        Node::Expr(e) => e,
    };
    let local = |e: &Expr| match &e.kind {
        ExprKind::Local(id) => Some(Place::Local(*id)),
        ExprKind::Var(i) => Some(Place::Var(*i)),
        _ => None,
    };
    match &e.kind {
        ExprKind::ListEdit { place, .. } => Some(*place),
        ExprKind::ListAdd { local, .. } | ExprKind::MapPut { local, .. } => {
            Some(Place::Local(*local))
        }
        ExprKind::MapKey {
            op: MapOp::Remove,
            var,
            ..
        } => Some(Place::Var(*var)),
        ExprKind::MapAt {
            op: MapOp::Remove,
            home,
            ..
        } => match home {
            MapHome::Local(id) => Some(Place::Local(*id)),
            MapHome::Value(m) => local(m),
        },
        ExprKind::ConservedVar { op, var, .. } if *op != ConservedUse::Value => {
            Some(Place::Var(*var))
        }
        ExprKind::ConservedHeld { op, target, .. } if *op != ConservedUse::Value => local(target),
        _ => None,
    }
}

/// Visit every statement and expression of `stmts`, each before what is inside it.
/// `visit` says whether to go on inside the one it is given.
pub fn walk<'s>(stmts: &'s [Stmt], visit: &mut dyn FnMut(Node<'s>) -> bool) {
    fn inside<'s>(
        exprs: Vec<&'s Expr>,
        lists: Vec<&'s [Stmt]>,
        visit: &mut dyn FnMut(Node<'s>) -> bool,
    ) {
        for e in exprs {
            if !visit(Node::Expr(e)) {
                continue;
            }
            let (mut es, mut ls) = (Vec::new(), Vec::new());
            children(e, &mut |x| es.push(x), &mut |l| ls.push(l));
            inside(es, ls, visit);
        }
        for l in lists {
            walk(l, visit);
        }
    }
    for s in stmts {
        if !visit(Node::Stmt(s)) {
            continue;
        }
        let (mut es, mut ls) = (Vec::new(), Vec::new());
        stmt_children(s, &mut |x| es.push(x), &mut |l| ls.push(l));
        inside(es, ls, visit);
    }
}

/// What [`visit_mut`] hands its visitor: an expression, after everything inside it,
/// or a statement's range.
pub enum Mut<'a> {
    Expr(&'a mut Expr),
    /// A `let`'s value, after it was visited, and the local it binds.
    Let(LocalId, &'a mut Expr),
    Range(&'a mut TextRange),
}

/// Visit every expression of `stmts` mutably, each after what is inside it (so a
/// visitor that replaces an expression sees its insides already visited), and every
/// statement's range.
pub fn visit_mut(stmts: &mut [Stmt], f: &mut dyn FnMut(Mut<'_>)) {
    map_stmts(stmts, f);
}

fn map_expr(e: &mut Expr, f: &mut dyn FnMut(Mut<'_>)) {
    match &mut e.kind {
        ExprKind::Host(h) => h.args.iter_mut().for_each(|a| map_expr(a, f)),
        ExprKind::Binary(_, a, b) => {
            map_expr(a, f);
            map_expr(b, f);
        }
        ExprKind::Unary(_, a)
        | ExprKind::BodyOf(a)
        | ExprKind::PlacedEntity(a)
        | ExprKind::ThingEntity(a)
        | ExprKind::ThingHandle(a)
        | ExprKind::ThingOn(a, _)
        | ExprKind::OwnThing { entity: a, .. }
        | ExprKind::UnitOn(a, _)
        | ExprKind::Count(a)
        | ExprKind::MapKey { key: a, .. } => map_expr(a, f),
        ExprKind::ListFn { list, arg, .. } => {
            map_expr(list, f);
            if let Some(a) = arg {
                map_expr(a, f);
            }
        }
        ExprKind::ListDraw { list, index } => {
            map_expr(list, f);
            map_expr(index, f);
        }
        ExprKind::Query {
            region: Some((within, of)),
            ..
        } => {
            map_expr(within, f);
            map_expr(of, f);
        }
        ExprKind::HostCall { receiver, args, .. }
        | ExprKind::TraitCall {
            thing: receiver,
            args,
            ..
        } => {
            map_expr(receiver, f);
            args.iter_mut().for_each(|a| map_expr(a, f));
        }
        ExprKind::ListAdd { item, .. } => map_expr(item, f),
        ExprKind::ListAt { list, index } | ExprKind::ListItem { list, index } => {
            map_expr(list, f);
            map_expr(index, f);
        }
        ExprKind::MapAt { home, key, or, .. } => {
            if let MapHome::Value(m) = home {
                map_expr(m, f);
            }
            map_expr(key, f);
            if let Some(d) = or {
                map_expr(d, f);
            }
        }
        ExprKind::MapPut { key, value, .. } => {
            map_expr(key, f);
            map_expr(value, f);
        }
        ExprKind::MapAllOf { map, .. } => map_expr(map, f),
        ExprKind::ListSet {
            list, index, value, ..
        } => {
            map_expr(list, f);
            map_expr(index, f);
            map_expr(value, f);
        }
        ExprKind::ListEdit { index, value, .. } => {
            if let Some(i) = index {
                map_expr(i, f);
            }
            if let Some(v) = value {
                map_expr(v, f);
            }
        }
        ExprKind::AddUnit { entity, .. } => map_expr(entity, f),
        ExprKind::Print { text, .. } => map_expr(text, f),
        ExprKind::StrOp { s, arg, .. } => {
            map_expr(s, f);
            if let Some(a) = arg {
                map_expr(a, f);
            }
        }
        ExprKind::Call { args, .. }
        | ExprKind::ConservedVar { args, .. }
        | ExprKind::Start { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::CaseValue { args, .. }
        | ExprKind::ListOf(args) => args.iter_mut().for_each(|a| map_expr(a, f)),
        ExprKind::MapOf(entries) => {
            for (k, v) in entries {
                map_expr(k, f);
                map_expr(v, f);
            }
        }
        ExprKind::Destroy(v) => map_expr(v, f),
        ExprKind::Field { base: x, .. }
        | ExprKind::VecOp(_, x)
        | ExprKind::ToTrait { value: x, .. }
        | ExprKind::CaseIs { value: x, .. }
        | ExprKind::CaseField { value: x, .. }
        | ExprKind::Has { value: x, .. }
        | ExprKind::RandomIn(x) => map_expr(x, f),
        ExprKind::VecWith(_, a, b) | ExprKind::ScriptCall { name: a, arg: b } => {
            map_expr(a, f);
            map_expr(b, f);
        }
        ExprKind::RangeOf { from, to, step, .. } => {
            map_expr(from, f);
            map_expr(to, f);
            if let Some(s) = step {
                map_expr(s, f);
            }
        }
        ExprKind::InRange { value, range } => {
            map_expr(value, f);
            map_expr(range, f);
        }
        ExprKind::OptChain { value, then, .. } => {
            map_expr(value, f);
            map_expr(then, f);
        }
        ExprKind::EnumName(x)
        | ExprKind::TraitName(x)
        | ExprKind::TraitNames(x)
        | ExprKind::RemoteRead { entity: x, .. } => map_expr(x, f),
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(x) = p {
                    map_expr(x, f);
                }
            }
        }
        ExprKind::Wait(w) => match &mut w.kind {
            WaitKind::Time(x) | WaitKind::Until(x) => map_expr(x, f),
            WaitKind::Job(call) => map_expr(call, f),
            WaitKind::Event(ev) => {
                for x in ev.on.iter_mut().chain(&mut ev.limit) {
                    map_expr(x, f);
                }
            }
            WaitKind::First(arms) => {
                for a in arms {
                    match &mut a.trigger {
                        Trigger::Time(x) | Trigger::Until(x) | Trigger::Call(x) => map_expr(x, f),
                        Trigger::Event(ev) => {
                            for x in ev.on.iter_mut() {
                                map_expr(x, f);
                            }
                        }
                    }
                    map_stmts(&mut a.stmts, f);
                    if let Some(v) = &mut a.value {
                        map_expr(v, f);
                    }
                }
            }
        },
        ExprKind::RemoteCall { entity, args, .. }
        | ExprKind::ConservedHeld {
            target: entity,
            args,
            ..
        } => {
            map_expr(entity, f);
            args.iter_mut().for_each(|a| map_expr(a, f));
        }
        ExprKind::Mint { count, reason, .. } => {
            map_expr(count, f);
            map_expr(reason, f);
        }
        ExprKind::Random { low, high } => {
            map_expr(low, f);
            map_expr(high, f);
        }
        ExprKind::Try(x)
        | ExprKind::ToInt(_, x)
        | ExprKind::ToFloat(x)
        | ExprKind::Some(x)
        | ExprKind::There(x) => map_expr(x, f),
        ExprKind::Maths(_, xs) => xs.iter_mut().for_each(|x| map_expr(x, f)),
        ExprKind::OptOr { value, default } => {
            map_expr(value, f);
            map_expr(default, f);
        }
        ExprKind::OptExit { value, exit } => {
            map_expr(value, f);
            map_stmts(std::slice::from_mut(exit), f);
        }
        ExprKind::OrElse { value, default } => {
            map_expr(value, f);
            map_expr(default, f);
        }
        ExprKind::OrExit { value, exit } => {
            map_expr(value, f);
            map_stmts(std::slice::from_mut(exit), f);
        }
        ExprKind::Match { scrutinee, arms } => {
            map_expr(scrutinee, f);
            for a in arms {
                map_stmts(&mut a.binds, f);
                if let Some(g) = &mut a.guard {
                    map_expr(g, f);
                }
                map_stmts(&mut a.stmts, f);
                if let Some(v) = &mut a.value {
                    map_expr(v, f);
                }
            }
        }
        ExprKind::If {
            cond,
            then,
            then_value,
            otherwise,
            else_value,
        } => {
            map_expr(cond, f);
            map_stmts(then, f);
            map_expr(then_value, f);
            map_stmts(otherwise, f);
            map_expr(else_value, f);
        }
        _ => {}
    }
    f(Mut::Expr(e));
}

fn map_stmts(v: &mut [Stmt], f: &mut dyn FnMut(Mut<'_>)) {
    for st in v {
        match st {
            Stmt::Let { local, init, range } => {
                map_expr(init, f);
                f(Mut::Let(*local, init));
                f(Mut::Range(range));
            }
            Stmt::Assign { value, range, .. } => {
                map_expr(value, f);
                f(Mut::Range(range));
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                range,
            } => {
                map_expr(cond, f);
                map_stmts(then, f);
                map_stmts(otherwise, f);
                f(Mut::Range(range));
            }
            Stmt::Expr(e) => map_expr(e, f),
            Stmt::Emit { range, args, .. } => {
                f(Mut::Range(range));
                for a in args {
                    map_expr(a, f);
                }
            }
            Stmt::Fail { range, values, .. } => {
                values.iter_mut().for_each(|x| map_expr(x, f));
                f(Mut::Range(range))
            }
            Stmt::Break { range } | Stmt::Continue { range } => f(Mut::Range(range)),
            Stmt::While {
                cond,
                body,
                step,
                range,
            } => {
                map_expr(cond, f);
                map_stmts(body, f);
                map_stmts(step, f);
                f(Mut::Range(range));
            }
            Stmt::For {
                items, body, range, ..
            } => {
                items.iter_mut().for_each(|x| map_expr(x, f));
                map_stmts(body, f);
                f(Mut::Range(range));
            }
            Stmt::ForIn {
                list, body, range, ..
            }
            | Stmt::ForMapAt {
                map: list,
                body,
                range,
                ..
            } => {
                map_expr(list, f);
                map_stmts(body, f);
                f(Mut::Range(range));
            }
            Stmt::Defer { body, range }
            | Stmt::Context { body, range, .. }
            | Stmt::ForMap { body, range, .. } => {
                map_stmts(body, f);
                f(Mut::Range(range));
            }
            Stmt::MapSet {
                key, value, range, ..
            } => {
                map_expr(key, f);
                map_expr(value, f);
                f(Mut::Range(range));
            }
            Stmt::IfLet {
                value,
                then,
                otherwise,
                range,
                ..
            } => {
                map_expr(value, f);
                map_stmts(then, f);
                map_stmts(otherwise, f);
                f(Mut::Range(range));
            }
            Stmt::Return { value, range } => {
                if let Some(v) = value {
                    map_expr(v, f);
                }
                f(Mut::Range(range));
            }
        }
    }
}

impl TypedBody {
    pub fn local(&self, id: LocalId) -> &Local {
        &self.locals[id.0 as usize]
    }

    /// The same body with every range moved by `delta` bytes.
    pub fn shifted(&self, delta: i64) -> TypedBody {
        let s = move |r: TextRange| {
            TextRange::new(
                (i64::from(r.start) + delta) as u32,
                (i64::from(r.end) + delta) as u32,
            )
        };
        let mut out = self.clone();
        for l in &mut out.locals {
            l.range = s(l.range);
        }
        map_stmts(&mut out.stmts, &mut |m| match m {
            Mut::Expr(e) => e.range = s(e.range),
            Mut::Range(r) => *r = s(*r),
            Mut::Let(..) => {}
        });
        out.range = s(out.range);
        out.header = s(out.header);
        out
    }
}
