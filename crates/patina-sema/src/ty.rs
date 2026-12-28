//! Types as the checker knows them.

use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// How a host type's values are carried in code (its machine slots follow from it).
/// The core's carriages are the first six; a host's handle types, its clock type and
/// its own flat layouts come from its surface profile (`types`), named there.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Repr {
    /// A reference to one of the host's assets by key (`@base:brass_key`): a string.
    Asset,
    /// Something an entity has (its inventory, its model): the entity.
    Entity,
    /// A named piece of something an entity has (a model's part): the entity and the
    /// name.
    EntityName,
    /// Carried as nothing: a scope (`world`), a query of it (`world.players`), a
    /// team kind (`Side`).
    Unit,
    /// A placed thing a setting points at, by its durable id (`let hill: Zone`).
    Placed,
    /// Something the host gave this machine to name it by later (a cue it played): a
    /// `u64`, carried as an int, 0 for none [P6; tags-and-cues].
    Handle,
    /// The host's carrier handle (its profile's `carrier`, Manifold's `Entity`), by
    /// its name: what units are on.
    Carrier(Interned<String>),
    /// The host's narrowed carrier (its profile's `narrowed`, Manifold's `Player`),
    /// by its name: a carrier too, and what a match on a carrier narrows to.
    Narrowed(Interned<String>),
    /// The type of the host's clock literal (`20:00`; its profile's `clock`,
    /// Manifold's `TimeOfDay`), by its name: whole seconds from midnight, 0 to
    /// 86,399 [A8; dec:186-187].
    Clock(Interned<String>),
    /// A flat value of a layout the host declares ([`FlatLayout`]).
    Flat(Interned<FlatLayout>),
}

/// A flat layout a host declares (`"point": { "flat": ["f64", "f64", "f64"],
/// "vector": true }` in its profile): the profile's word for it, its machine values
/// and what the core may do with it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FlatLayout {
    /// The profile's representation word (`point`): a host's own code finds its
    /// layouts by it.
    pub word: String,
    /// Its name where a kept value's shape is spelled out (`Point`): what
    /// [`Repr`]'s `Debug` says, which a kept frame's layout hashes.
    pub name: String,
    /// The machine values, in order.
    pub slots: Vec<patina_host::types::Slot>,
    /// Can't be copied, only handed over, and can't vanish [A6].
    pub unique: bool,
    /// What a unique value's count is in (`patina_host::types::FlatDecl::counts`).
    pub counts: Option<String>,
    /// A vector of three numbers: adds, subtracts and compares axis by axis.
    pub vector: bool,
    /// Carried to the host as plain values (postcard), counted by its slots.
    pub plain: bool,
    /// How a value is kept across a wait, when not as its slots are
    /// (`patina_host::types::FlatDecl::kept`).
    pub kept: Option<Vec<patina_host::types::Kept>>,
    /// What a kept frame's shape says of the value after its name, when it is
    /// kept so (`patina_host::types::FlatDecl::kept_note`).
    pub kept_note: Option<String>,
    /// How a value is written in a call between mods (`FlatDecl::wire`).
    pub wire: Option<Vec<patina_host::types::WirePart>>,
}

/// A carriage by its name, as a kept frame's layout spells it (`Point`, `Asset`):
/// the core's by their own names, a flat layout by its declared name.
impl fmt::Debug for Repr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Repr::Asset => f.write_str("Asset"),
            Repr::Entity => f.write_str("Entity"),
            Repr::EntityName => f.write_str("EntityName"),
            Repr::Unit => f.write_str("Unit"),
            Repr::Placed => f.write_str("Placed"),
            Repr::Handle => f.write_str("Handle"),
            Repr::Carrier(n) => write!(f, "Carrier({})", **n),
            Repr::Narrowed(n) => write!(f, "Narrowed({})", **n),
            Repr::Clock(n) => write!(f, "Clock({})", **n),
            Repr::Flat(l) => f.write_str(&l.name),
        }
    }
}

impl Repr {
    /// The carriage of the host's representation `decl` (by its word `word`), as its
    /// profile declares it; `None` for a core carriage this compiler doesn't know.
    pub fn of(word: &str, decl: Option<&patina_host::types::ReprDecl>) -> Option<Repr> {
        use patina_host::types::ReprDecl;
        let core = match decl {
            None => word,
            Some(ReprDecl::Core(c)) => c.as_str(),
            Some(ReprDecl::Flat(f)) => {
                return Some(Repr::Flat(intern(
                    &LAYOUTS,
                    FlatLayout {
                        word: word.to_string(),
                        name: f.name.clone().unwrap_or_else(|| word.to_string()),
                        slots: f.slots.clone(),
                        unique: f.unique,
                        counts: f.counts.clone(),
                        vector: f.vector,
                        plain: f.plain,
                        kept: f.kept.clone(),
                        kept_note: f.kept_note.clone(),
                        wire: f.wire.clone(),
                    },
                )));
            }
        };
        Some(match core {
            "asset" => Repr::Asset,
            "entity" => Repr::Entity,
            "entity_name" => Repr::EntityName,
            "unit" => Repr::Unit,
            "placed" => Repr::Placed,
            "handle" => Repr::Handle,
            _ => return None,
        })
    }

    /// A handle or the clock's type, by its name in the profile.
    pub fn named(role: fn(Interned<String>) -> Repr, name: &str) -> Repr {
        role(intern(&NAMES, name.to_string()))
    }

    /// The flat layout, if the host declared this one.
    pub fn layout(self) -> Option<Interned<FlatLayout>> {
        match self {
            Repr::Flat(l) => Some(l),
            _ => None,
        }
    }

    /// Whether this is the host's flat layout of word `word` (`point`): how a host's
    /// own code knows its types.
    pub fn is_layout(self, word: &str) -> bool {
        self.layout().is_some_and(|l| l.word == word)
    }

    /// The name of a handle or of the clock's type, which the type is called by.
    pub fn name(self) -> Option<Interned<String>> {
        match self {
            Repr::Carrier(n) | Repr::Narrowed(n) | Repr::Clock(n) => Some(n),
            _ => None,
        }
    }
}

/// A struct's shape: its name and its fields in order [A4]. Interned, so a [`Ty`]
/// stays `Copy`; two structs are the same type when they have the same name and
/// fields.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StructTy {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    /// `unique struct`: unique whatever its fields hold [A6; lang-core-4].
    pub unique: bool,
    /// The host's own struct (`Body`): never the same type as a mod's struct of
    /// its name and fields, which hides it in the mod's code (`engine.Body`) [X1;
    /// the owner's decisions, 2026-11-14 and 2026-12-04].
    pub host: bool,
}

impl StructTy {
    pub fn field(&self, name: &str) -> Option<(usize, Ty)> {
        self.fields
            .iter()
            .position(|(n, _)| n == name)
            .map(|i| (i, self.fields[i].1))
    }
}

/// An enum whose cases carry values (`enum Step { keep(velocity: Vec3), end(why:
/// MotionEnd) }`): its name and each case's fields [A3]. Interned like a struct.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PayloadTy {
    pub name: String,
    pub cases: Vec<(String, Vec<(String, Ty)>)>,
}

impl PayloadTy {
    pub fn case(&self, name: &str) -> Option<usize> {
        self.cases.iter().position(|(n, _)| n == name)
    }
}

/// The generation of the interned values: [`collect`] frees them all and starts the
/// next one.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// A value a type points at (a struct's shape, what a list holds), interned so a
/// [`Ty`] stays `Copy`. Handles are compared by identity (interning makes equal
/// values one), hashed and printed by their value (as the references they replace
/// were), and followed only in the generation that made them: a process that runs
/// for long (the language server) frees what it no longer uses with [`collect`], and
/// a handle kept past that is refused when followed, never read.
pub struct Interned<T> {
    value: NonNull<T>,
    generation: u32,
}

// SAFETY: a handle is a shared reference to an immutable `T` that only [`collect`]
// frees, under its own contract.
unsafe impl<T: Sync> Send for Interned<T> {}
unsafe impl<T: Sync> Sync for Interned<T> {}

impl<T> Clone for Interned<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Interned<T> {}

impl<T> Deref for Interned<T> {
    type Target = T;
    fn deref(&self) -> &T {
        assert!(
            self.generation == GENERATION.load(Ordering::Relaxed),
            "a type made before the compiler's types were collected was used after"
        );
        // SAFETY: the value was boxed by `intern` and is freed only by `collect`,
        // which starts a new generation first: this handle's is current.
        unsafe { self.value.as_ref() }
    }
}

impl<T> PartialEq for Interned<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value && self.generation == other.generation
    }
}

impl<T> Eq for Interned<T> {}

impl<T: Hash> Hash for Interned<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state)
    }
}

impl<T: fmt::Debug> fmt::Debug for Interned<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: fmt::Display> fmt::Display for Interned<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// The values of one kind interned in this generation, found by their hash.
struct Table<T> {
    by_hash: HashMap<u64, Vec<NonNull<T>>>,
    count: usize,
}

// SAFETY: the table owns its boxes; they are shared only as `Interned`, Send and Sync
// when `T` is Sync.
unsafe impl<T: Sync + Send> Send for Table<T> {}

type Store<T> = LazyLock<Mutex<Table<T>>>;

fn table<T>() -> Mutex<Table<T>> {
    Mutex::new(Table {
        by_hash: HashMap::new(),
        count: 0,
    })
}

const fn store<T>() -> Store<T> {
    LazyLock::new(table::<T>)
}

static OPTS: Store<Ty> = store();
static LISTS: Store<Ty> = store();
static MAPS: Store<(Ty, Ty)> = store();
static RANGES: Store<Ty> = store();
static SQUARES: Store<Ty> = store();
static STRUCTS: Store<StructTy> = store();
static PAYLOADS: Store<PayloadTy> = store();
static KEYED: Store<String> = store();
static NAMES: Store<String> = store();
static LAYOUTS: Store<FlatLayout> = store();

fn lock<T>(store: &Store<T>) -> MutexGuard<'_, Table<T>> {
    // A panic while interning leaves the table whole (a value is added at the end).
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

fn intern<T: Eq + Hash>(store: &Store<T>, value: T) -> Interned<T> {
    // A table's own: the hash only finds the value in this process.
    let mut h = std::hash::DefaultHasher::new();
    value.hash(&mut h);
    let key = h.finish();
    let generation = GENERATION.load(Ordering::Relaxed);
    let mut table = lock(store);
    let same = table.by_hash.entry(key).or_default();
    // SAFETY: every pointer in the table is a live box of this generation.
    if let Some(p) = same.iter().find(|p| unsafe { p.as_ref() } == &value) {
        return Interned {
            value: *p,
            generation,
        };
    }
    let p = NonNull::from(Box::leak(Box::new(value)));
    same.push(p);
    table.count += 1;
    Interned {
        value: p,
        generation,
    }
}

fn free<T>(table: &mut Table<T>) {
    for (_, same) in table.by_hash.drain() {
        for p in same {
            // SAFETY: each pointer came from `Box::leak` in `intern`, is in the table
            // once, and is dropped once, here.
            drop(unsafe { Box::from_raw(p.as_ptr()) });
        }
    }
    table.count = 0;
}

/// A name kept as a `Copy` handle, interned with the host's type names: what a
/// host's place says it is ([`crate::thir::HostPlace::key`]).
pub fn intern_name(name: &str) -> Interned<String> {
    intern(&NAMES, name.to_string())
}

/// How many values are interned now: what [`collect`] would free.
pub fn interned() -> usize {
    lock(&OPTS).count
        + lock(&LISTS).count
        + lock(&MAPS).count
        + lock(&RANGES).count
        + lock(&SQUARES).count
        + lock(&STRUCTS).count
        + lock(&PAYLOADS).count
        + lock(&KEYED).count
        + lock(&NAMES).count
        + lock(&LAYOUTS).count
}

/// Free every interned value (struct shapes, enums whose cases carry values, the
/// optional, list, map and range types, and blocks read as a type) and start the
/// next generation. Interning keeps one of each shape for good otherwise: a language
/// server whose writer edits a struct's declaration makes a shape per edit.
///
/// A [`Ty`] made before the call still compares and copies, and panics if what it
/// points at is followed (its fields, its name), so a holder that was missed fails
/// loudly instead of reading freed memory.
///
/// # Safety
///
/// No reference got by following a handle (`&StructTy`, `&Ty`) may be alive across
/// the call, on any thread, and no other thread may intern or follow a handle during
/// it. The caller drops what holds types (the compiler's databases, analyses, the
/// host's prelude) first: they could not be used again.
pub unsafe fn collect() {
    // Every table is locked while the generation moves and its values are freed: an
    // `intern` racing the call (which the contract excludes) would still not mix
    // generations in one table.
    let (mut opts, mut lists, mut maps, mut ranges, mut structs, mut payloads) = (
        lock(&OPTS),
        lock(&LISTS),
        lock(&MAPS),
        lock(&RANGES),
        lock(&STRUCTS),
        lock(&PAYLOADS),
    );
    let mut keyed = lock(&KEYED);
    let mut squares = lock(&SQUARES);
    let (mut names, mut layouts) = (lock(&NAMES), lock(&LAYOUTS));
    GENERATION.fetch_add(1, Ordering::Relaxed);
    free(&mut opts);
    free(&mut lists);
    free(&mut maps);
    free(&mut ranges);
    free(&mut structs);
    free(&mut payloads);
    free(&mut keyed);
    free(&mut squares);
    free(&mut names);
    free(&mut layouts);
}

/// A type of the host's: one its prelude declares (`host type Item: asset(item)`) or
/// one its profile builds in (a handle, the clock's type), by its index in the
/// prelude's types, and how it is carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostTy {
    pub id: u16,
    pub repr: Repr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    Float,
    Bool,
    /// Internal text [C11].
    Str,
    /// Player-facing text [C11].
    Text,
    /// A number with an angle unit (`90deg`), in radians.
    Angle,
    /// A number with a time unit (`0.4s`), in seconds.
    Time,
    /// A number with a distance unit (`20m`), in metres.
    Distance,
    /// A rate of distance (`18m/s`), in metres per second.
    Speed,
    /// A rate of speed (`9.8m/s/s`), in metres per second per second [P4, revised
    /// 2026-12-01].
    Acceleration,
    /// A rate of angle (`180deg/s`, `0.5turn/s`), in radians per second: an angle
    /// over a time, written `spin` [D10; the owner's decision, 2026-12-04].
    Spin,
    /// How often (`2/s`), a second [T5]. One over a rate is a time.
    Rate,
    /// A quantity times its own kind (`d * d`, a distance times a distance: m²), in
    /// its kind's unit squared, by the kind [P7; the owner's decision, 2026-12-05].
    /// No type is written for one: a local holds it, it adds, compares and scales as
    /// its kind does, and `sqrt` gives its kind back.
    Squared(Interned<Ty>),
    /// A point in real-world time (`now()`), in milliseconds since 1970 UTC [A8].
    Moment,
    /// A struct value [A4].
    Struct(Interned<StructTy>),
    /// A value of an enum whose cases carry values [A3].
    Payload(Interned<PayloadTy>),
    /// A trait, as a parameter's type: any struct offering it, the function
    /// instantiated for each [X3]. By its index in the prelude's traits.
    Trait(u16),
    /// A thing that offers a trait, whatever mod it is from (`thing: Freezable`):
    /// an entity and the unit on it that offers the trait, by reference [X3].
    /// Only what the trait promises can be called on it. By the trait's index in
    /// the prelude's traits.
    Thing(u16),
    /// A list of them (`[Freezable]`): what a query gives [T3].
    List(Interned<Ty>),
    /// A map from keys to values (`[int: Listing]`), in the order its entries were
    /// added [A5]: the key's type, then the value's.
    Map(Interned<(Ty, Ty)>),
    /// A range of ints or of a float or quantity (`1..20`, `0 until n`, `1s..3s`),
    /// by what it counts [T4]. No type is written for one: a local holds it, and
    /// `in`, `for` and `random(in:)` take it.
    Range(Interned<Ty>),
    /// A type of the host's: its prelude's, a handle its profile builds in (the
    /// carrier, Manifold's `Entity`, and the carrier narrowed, its `Player`) or its
    /// clock literal's type ([`Repr`]).
    Host(HostTy),
    /// An enum of the host's prelude, by its index there.
    Enum(u16),
    /// A unit of the mod (what a `needs` names), by its index in the mod.
    Needed(u16),
    /// A unit of the mod on another entity (`player.CoinPurse`), by its index:
    /// carried as that entity.
    Remote(u16),
    /// A unit of a conserved kind the mod declares (a host's
    /// [`patina_host::surface::KindClass::Conserved`] kind, Manifold's `pub amount
    /// Coins`), by its index: a value in flight, which can't be copied or vanish
    /// [O7].
    Conserved(u16),
    /// A paused call running alongside (`start f()`), by its task id [M3].
    Task,
    /// A host value read as the data type keyed `key` (Manifold's block read as
    /// one type, `world.block_at(p, as: @base:farmland)`): one whole number the
    /// host gives meaning, whose members its dialect gives, from the type's data
    /// [B6; blocks-1]. A dialect makes it ([`crate::dialect::Dialect::call_member`]);
    /// no type a script writes.
    Keyed(Interned<String>),
    /// A unit of a per-handle kind ([`patina_host::surface::KindClass::PerHandle`])
    /// that a query found, as a thing's handle part (`thing.<kind word>`): its
    /// type's offer id and its cell, the thing's lasting form [X3, X5]. What else it
    /// is asked (its type, where it is) is the host's dialect's to say
    /// ([`crate::dialect::Query::Member`]). No type a script writes.
    FoundHandle,
    /// A value that may be missing (`Task?`, `Team?`) [F1].
    Opt(Interned<Ty>),
    /// `none` before the context says what it is missing.
    None,
    Unit,
    /// A mistake already reported: every check accepts it, so one mistake gives one
    /// error.
    Error,
}

impl Ty {
    /// A type of the language written in source: `int`, `time`. The host's types
    /// (its prelude's, and the handles and clock type its profile builds in) and the
    /// mod's are looked up by the checker.
    pub fn builtin(name: &str) -> Option<Ty> {
        Some(match name {
            "int" => Ty::Int,
            "float" => Ty::Float,
            "bool" => Ty::Bool,
            "string" => Ty::Str,
            "text" => Ty::Text,
            "angle" => Ty::Angle,
            "time" => Ty::Time,
            "distance" => Ty::Distance,
            "speed" => Ty::Speed,
            "acceleration" => Ty::Acceleration,
            "spin" => Ty::Spin,
            "rate" => Ty::Rate,
            "Moment" => Ty::Moment,
            "Task" => Ty::Task,
            _ => return None,
        })
    }

    /// The old name for [`Ty::builtin`].
    pub fn from_name(name: &str) -> Option<Ty> {
        Ty::builtin(name)
    }

    pub fn is_error(self) -> bool {
        self == Ty::Error
    }

    /// `T?`. Optional types are interned, so a type stays `Copy`.
    pub fn opt(inner: Ty) -> Ty {
        if let Ty::Opt(_) | Ty::Error = inner {
            return inner;
        }
        Ty::Opt(intern(&OPTS, inner))
    }

    /// `[T]`. List types are interned, so a type stays `Copy`.
    pub fn list(item: Ty) -> Ty {
        if item.is_error() {
            return item;
        }
        Ty::List(intern(&LISTS, item))
    }

    /// `[K: V]`. Map types are interned, so a type stays `Copy`.
    pub fn map(key: Ty, value: Ty) -> Ty {
        if key.is_error() || value.is_error() {
            return Ty::Error;
        }
        Ty::Map(intern(&MAPS, (key, value)))
    }

    /// A host value read as the data type `key` ([`Ty::Keyed`]) [B6; blocks-1].
    pub fn keyed(key: &str) -> Ty {
        Ty::Keyed(intern(&KEYED, key.to_string()))
    }

    /// A range of `of`: ints, or a float or quantity. Range types are interned, so
    /// a type stays `Copy` [T4].
    pub fn range(of: Ty) -> Ty {
        if of.is_error() {
            return of;
        }
        Ty::Range(intern(&RANGES, of))
    }

    /// A quantity times its own kind: `d * d` of a distance is a squared distance
    /// [P7; the owner's decision, 2026-12-05]. Interned, so a type stays `Copy`.
    pub fn squared(of: Ty) -> Ty {
        if of.is_error() {
            return of;
        }
        Ty::Squared(intern(&SQUARES, of))
    }

    /// The kind a squared quantity is the square of: what `sqrt` gives of it.
    pub fn squared_of(self) -> Option<Ty> {
        match self {
            Ty::Squared(t) => Some(*t),
            _ => None,
        }
    }

    /// A number with a unit, or a squared one: what a function of plain numbers
    /// refuses until it is made plain.
    pub fn has_unit(self) -> bool {
        self.is_quantity() || matches!(self, Ty::Squared(_))
    }

    /// What a range counts.
    pub fn range_of(self) -> Option<Ty> {
        match self {
            Ty::Range(t) => Some(*t),
            _ => None,
        }
    }

    /// A map's key type and value type.
    pub fn map_types(self) -> Option<(Ty, Ty)> {
        match self {
            Ty::Map(kv) => Some(*kv),
            _ => None,
        }
    }

    /// What a list holds.
    pub fn item(self) -> Option<Ty> {
        match self {
            Ty::List(t) => Some(*t),
            _ => None,
        }
    }

    /// Whether a value of this type is, or holds, a thing found in the world or a
    /// list of them: it lives inside one run, and nowhere else in this compiler.
    pub fn holds_a_thing(self) -> bool {
        match self {
            Ty::Thing(_) | Ty::List(_) => true,
            Ty::Opt(t) => t.holds_a_thing(),
            Ty::Struct(s) => s.fields.iter().any(|(_, t)| t.holds_a_thing()),
            _ => false,
        }
    }

    /// A host type of a flat layout the host declares unique (Manifold's
    /// `ItemStack`) [A6].
    pub fn is_unique_host(self) -> bool {
        matches!(self, Ty::Host(h) if h.repr.layout().is_some_and(|l| l.unique))
    }

    /// What a unique value's count is in, as a split's messages and the reload
    /// shape say it: its host layout's `counts` word (Manifold's `items`), else
    /// [`Ty::COUNT_WORD`].
    pub fn count_word(self) -> String {
        match self {
            Ty::Host(h) => h.repr.layout().and_then(|l| l.counts.clone()),
            _ => None,
        }
        .unwrap_or_else(|| Ty::COUNT_WORD.to_string())
    }

    /// What a unique value's count is in when nothing names it.
    pub const COUNT_WORD: &str = "pieces";

    /// The host's carrier (Manifold's `Entity`): what units are on.
    pub fn is_carrier(self) -> bool {
        matches!(self, Ty::Host(h) if matches!(h.repr, Repr::Carrier(_)))
    }

    /// The host's narrowed carrier (Manifold's `Player`): a carrier too.
    pub fn is_narrowed(self) -> bool {
        matches!(self, Ty::Host(h) if matches!(h.repr, Repr::Narrowed(_)))
    }

    /// The carrier or the narrowed carrier: a value that is a carrier.
    pub fn is_a_carrier(self) -> bool {
        self.is_carrier() || self.is_narrowed()
    }

    /// The type of the host's clock literal (Manifold's `TimeOfDay`).
    pub fn is_clock(self) -> bool {
        matches!(self, Ty::Host(h) if matches!(h.repr, Repr::Clock(_)))
    }

    /// A host type of a vector layout of floats (Manifold's `Vec3`).
    pub fn is_float_vector(self) -> bool {
        self.vector_of(patina_host::types::Slot::F64)
    }

    /// A host type of a vector layout of whole numbers (Manifold's `BlockPos`).
    pub fn is_whole_vector(self) -> bool {
        self.vector_of(patina_host::types::Slot::I64)
    }

    /// A unique host value written as a handle, its kind's name and a count
    /// (`"wire": ["handle", "text", "int"]`; Manifold's item stack): a row or a
    /// setting holds it as its kind and count, never the handle.
    pub fn is_counted_kind(self) -> bool {
        use patina_host::types::WirePart as W;
        matches!(self, Ty::Host(h) if h.repr.layout().is_some_and(|l| l.unique
            && l.wire.as_deref() == Some(&[W::Handle, W::Text, W::Int][..])))
    }

    fn vector_of(self, slot: patina_host::types::Slot) -> bool {
        matches!(self, Ty::Host(h)
            if h.repr.layout().is_some_and(|l| l.vector && l.slots.first() == Some(&slot)))
    }

    /// Whether a value of this type can't be copied, only handed over, and can't
    /// vanish [A6, A9]: a conserved unit, a host type of a unique layout (an item
    /// stack), and a struct, an enum's case, an optional or a list holding one [B7].
    pub fn is_unique(self) -> bool {
        match self {
            Ty::Conserved(_) => true,
            Ty::Host(_) => self.is_unique_host(),
            // A list of stacks (`Loot.roll(…)` kept in a local) is in one place at a
            // time, as each of its items is [A6; B7].
            Ty::Opt(t) | Ty::List(t) => t.is_unique(),
            Ty::Struct(s) => s.unique || s.fields.iter().any(|(_, t)| t.is_unique()),
            Ty::Payload(p) => p
                .cases
                .iter()
                .any(|(_, fields)| fields.iter().any(|(_, t)| t.is_unique())),
            _ => false,
        }
    }

    /// Whether a value of this type is, or holds, a list: it lives in one run's
    /// memory, so it is not kept across a wait in this compiler. (A thing or an
    /// entity is kept, by its lasting id [T6].)
    pub fn holds_a_list(self) -> bool {
        match self {
            Ty::List(_) => true,
            Ty::Opt(t) => t.holds_a_list(),
            Ty::Struct(s) => s.fields.iter().any(|(_, t)| t.holds_a_list()),
            _ => false,
        }
    }

    /// Whether a value of this type is, or holds, a map: a map lives in one run's
    /// memory, so it is not kept across a wait in this compiler (a list is, since
    /// lang-core-2).
    pub fn holds_a_map(self) -> bool {
        match self {
            Ty::Map(_) => true,
            Ty::Opt(t) | Ty::List(t) => t.holds_a_map(),
            Ty::Struct(s) => s.fields.iter().any(|(_, t)| t.holds_a_map()),
            _ => false,
        }
    }

    /// A struct type, interned.
    pub fn strukt(s: StructTy) -> Ty {
        Ty::Struct(intern(&STRUCTS, s))
    }

    /// An enum with values in its cases, interned.
    pub fn payload(p: PayloadTy) -> Ty {
        Ty::Payload(intern(&PAYLOADS, p))
    }

    /// What a `T?` holds when it isn't `none`.
    pub fn inner(self) -> Option<Ty> {
        match self {
            Ty::Opt(t) => Some(*t),
            _ => None,
        }
    }

    /// A number with a unit.
    pub fn is_quantity(self) -> bool {
        matches!(
            self,
            Ty::Angle
                | Ty::Time
                | Ty::Distance
                | Ty::Speed
                | Ty::Acceleration
                | Ty::Spin
                | Ty::Rate
        )
    }

    /// The most bytes a value of this type takes when it is handed to the host
    /// as plain values (postcard: a varint for a number, a byte for a bool or
    /// whether an optional is there, eight for a float): a motion's values, a
    /// value given to a host function that takes a trait [X3]. What can't be
    /// carried that way counts nothing (P0427 refuses it in a struct that goes
    /// there).
    pub fn postcard_size(self) -> u32 {
        match self {
            Ty::Struct(s) => s
                .fields
                .iter()
                .map(|(_, t)| t.postcard_size())
                .sum::<u32>()
                .max(1),
            // Eight bytes a float, ten at most a whole number.
            Ty::Host(h) if h.repr.layout().is_some_and(|l| l.plain) => {
                h.repr.layout().map_or(0, |l| {
                    l.slots
                        .iter()
                        .map(|s| match s {
                            patina_host::types::Slot::F64 => 8,
                            patina_host::types::Slot::I64 => 10,
                            patina_host::types::Slot::I32 => 5,
                        })
                        .sum()
                })
            }
            Ty::Int => 10,
            Ty::Bool => 1,
            Ty::Enum(_) => 5,
            t if t.is_floating() => 8,
            // Whether it is there, then the value.
            Ty::Opt(t) => 1 + t.postcard_size(),
            // The case, then the widest case's values.
            Ty::Payload(p) => {
                5 + p
                    .cases
                    .iter()
                    .map(|(_, fields)| fields.iter().map(|(_, t)| t.postcard_size()).sum::<u32>())
                    .max()
                    .unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// A float underneath: plain floats, quantities and squared quantities.
    pub fn is_floating(self) -> bool {
        matches!(
            self,
            Ty::Float
                | Ty::Angle
                | Ty::Time
                | Ty::Distance
                | Ty::Speed
                | Ty::Acceleration
                | Ty::Spin
                | Ty::Rate
                | Ty::Squared(_)
        )
    }

    /// Whether a value of this type takes no bytes in the value encoding
    /// (`docs/reference/value-encoding.md`): `nothing`, a host type carried as
    /// nothing, and a struct whose fields all take none (one with no fields). Such a
    /// type is no list's item where a list crosses between mods: a reader bounds a
    /// list's items by the bytes after its length.
    pub fn takes_no_bytes(self) -> bool {
        match self {
            Ty::Unit => true,
            Ty::Host(h) => h.repr == Repr::Unit,
            Ty::Struct(s) => s.fields.iter().all(|(_, t)| t.takes_no_bytes()),
            Ty::Opt(t) if t.has_niche() => t.takes_no_bytes(),
            _ => false,
        }
    }

    /// Whether `none` of `T?` is a value `T` never takes (a task id of 0, an enum
    /// case of -1, a placed thing's id of 0), so `T?` is carried as a `T`. Any other
    /// optional carries whether it is there first [F1].
    pub fn has_niche(self) -> bool {
        match self {
            Ty::Task | Ty::Enum(_) => true,
            Ty::Host(h) => matches!(h.repr, Repr::Placed | Repr::Unit | Repr::Handle),
            _ => false,
        }
    }

    /// Whether a value of type `self` may stand where `want` is expected. The
    /// narrowed carrier is a carrier (a `Player` is an `Entity`, its body), and
    /// anything goes with an earlier error.
    pub fn fits(self, want: Ty) -> bool {
        self == want
            || self.is_error()
            || want.is_error()
            || (self.is_narrowed() && want.is_carrier())
            // A placed thing or a team is an entity by its lasting id [M1, M6].
            || (matches!(self, Ty::Host(h) if h.repr == Repr::Placed) && want.is_carrier())
            || (self == Ty::None && matches!(want, Ty::Opt(_)))
            || want.inner().is_some_and(|w| self.fits(w))
    }
}

/// Names for messages, which need the prelude's and the mod's names.
pub trait Names {
    fn host_type_name(&self, id: u16) -> String;
    fn enum_name(&self, id: u16) -> String;
    fn unit_name(&self, id: u16) -> String;
    /// The name of the mod's conserved unit `id` ([`Ty::Conserved`]).
    fn conserved_name(&self, id: u16) -> String;
    fn trait_name(&self, id: u16) -> String {
        format!("trait {id}")
    }
    /// Whether `ty` is the host's enum whose cases carry values or struct that the
    /// mod's own of its name hides (`enum Step`, `struct Body`): named "the
    /// engine's `Step`".
    fn hidden(&self, _ty: Ty) -> bool {
        false
    }
    /// The name of the host's own type `name` where the mod's hides it, marked for
    /// messages ([`crate::diag::host_named`]) in the host's words.
    fn host_named(&self, name: &str) -> String {
        crate::diag::host_named(crate::diag::HostWords::NEUTRAL, name)
    }
    /// What a message calls a [`Ty::FoundHandle`]: the host's word for its
    /// per-handle kind, or `handle`.
    fn found_handle(&self) -> String {
        "handle".into()
    }
}

/// [`Names`] as an editor shows them outside a message: a host's type the mod's own
/// of its name hides reads "engine's Body" ([`crate::diag::plain`]), where a message
/// reads "the engine's `Body`". Derefs to the names it shows.
pub struct Shown<N>(pub N);

impl<N> std::ops::Deref for Shown<N> {
    type Target = N;
    fn deref(&self) -> &N {
        &self.0
    }
}

impl<N: Names> Names for Shown<N> {
    fn host_type_name(&self, id: u16) -> String {
        crate::diag::plain(&self.0.host_type_name(id))
    }
    fn enum_name(&self, id: u16) -> String {
        crate::diag::plain(&self.0.enum_name(id))
    }
    fn unit_name(&self, id: u16) -> String {
        self.0.unit_name(id)
    }
    fn conserved_name(&self, id: u16) -> String {
        self.0.conserved_name(id)
    }
    fn trait_name(&self, id: u16) -> String {
        crate::diag::plain(&self.0.trait_name(id))
    }
    fn hidden(&self, ty: Ty) -> bool {
        self.0.hidden(ty)
    }
    fn host_named(&self, name: &str) -> String {
        crate::diag::plain(&self.0.host_named(name))
    }
    fn found_handle(&self) -> String {
        self.0.found_handle()
    }
}

impl Ty {
    /// The type's name: `int`, `Player`, `Item`, `Hinge`.
    pub fn name(self, n: &dyn Names) -> String {
        match self {
            Ty::Host(h) => n.host_type_name(h.id),
            Ty::Enum(e) => n.enum_name(e),
            Ty::Needed(c) | Ty::Remote(c) => n.unit_name(c),
            Ty::Conserved(a) => n.conserved_name(a),
            Ty::Trait(t) | Ty::Thing(t) => n.trait_name(t),
            Ty::List(t) => format!("[{}]", t.name(n)),
            Ty::Map(kv) => format!("[{}: {}]", kv.0.name(n), kv.1.name(n)),
            Ty::Opt(t) => format!("{}?", t.name(n)),
            Ty::Range(t) => format!("range of {}s", t.name(n)),
            Ty::Squared(t) => format!("squared {}", t.name(n)),
            Ty::Payload(p) if n.hidden(self) => n.host_named(&p.name),
            Ty::Struct(s) if n.hidden(self) => n.host_named(&s.name),
            Ty::FoundHandle => n.found_handle(),
            other => other.to_string(),
        }
    }

    /// With an article, for messages: "an int", "a Player", "an Item".
    pub fn a_named(self, n: &dyn Names) -> String {
        match self {
            Ty::Unit => "nothing".into(),
            _ => {
                let name = self.name(n);
                // A host type whose name the mod's own type took
                // (`HostPrelude::shadowed`): "the engine's Aim".
                if crate::diag::is_host_named(&name) {
                    return format!("the {name}");
                }
                let vowel = name
                    .chars()
                    .next()
                    .is_some_and(|c| "aeiouAEIOU".contains(c));
                format!("{} {name}", if vowel { "an" } else { "a" })
            }
        }
    }

    /// With an article, for types that need no names: "an int", "a Player".
    pub fn a(self) -> String {
        match self {
            Ty::Int => "an int".into(),
            Ty::Angle => "an angle".into(),
            Ty::Unit => "nothing".into(),
            // A handle or the clock's type, by its name: "an Entity", "a Player".
            Ty::Host(h) if let Some(n) = h.repr.name() => {
                let vowel = n.starts_with(|c: char| "aeiouAEIOU".contains(c));
                format!("{} {}", if vowel { "an" } else { "a" }, *n)
            }
            other => format!("a {other}"),
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Ty::Int => "int",
            Ty::Float => "float",
            Ty::Bool => "bool",
            Ty::Str => "string",
            Ty::Text => "text",
            Ty::Angle => "angle",
            Ty::Time => "time",
            Ty::Distance => "distance",
            Ty::Speed => "speed",
            Ty::Acceleration => "acceleration",
            Ty::Spin => "spin",
            Ty::Rate => "rate",
            Ty::Moment => "Moment",
            Ty::Struct(s) => return f.write_str(&s.name),
            Ty::Payload(p) => return f.write_str(&p.name),
            Ty::Trait(_) | Ty::Thing(_) => "{trait}",
            Ty::List(t) => return write!(f, "[{t}]"),
            Ty::Map(kv) => return write!(f, "[{}: {}]", kv.0, kv.1),
            Ty::Range(t) => return write!(f, "range of {t}s"),
            Ty::Squared(t) => return write!(f, "squared {t}"),
            Ty::Host(h) => match h.repr.name() {
                Some(n) => return f.write_str(&n),
                None => "{host type}",
            },
            Ty::Enum(_) => "{enum}",
            Ty::Needed(_) | Ty::Remote(_) => "{unit}",
            Ty::Conserved(_) => "{conserved}",
            Ty::Task => "Task",
            Ty::Keyed(k) => return write!(f, "@{} as read", **k),
            Ty::FoundHandle => "{found handle}",
            Ty::Opt(t) => return write!(f, "{t}?"),
            Ty::None => "none",
            Ty::Unit => "nothing",
            Ty::Error => "{unknown}",
        })
    }
}
