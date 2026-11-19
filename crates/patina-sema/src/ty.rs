//! Types as the checker knows them.

use std::fmt;

/// How a host type's values are carried in code (its machine slots follow from it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// A place in the world: three floats, in metres [P5].
    Point,
    /// What a trace hit: its point, its distance and the entity, if one [P5].
    Hit,
    /// Items of one kind the run holds (`ItemStack`): the engine's held value, its
    /// kind and its count. Unique [A6].
    Stack,
    /// A block's place, or how far one is from another: three whole numbers, in
    /// blocks [B6].
    BlockPos,
}

/// A struct's shape: its name and its fields in order [A4]. Interned, so a [`Ty`]
/// stays `Copy`; two structs are the same type when they have the same name and
/// fields.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StructTy {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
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

fn intern<T: PartialEq + 'static>(
    store: &'static std::sync::OnceLock<std::sync::Mutex<Vec<&'static T>>>,
    value: T,
) -> &'static T {
    let mut v = store
        .get_or_init(|| std::sync::Mutex::new(Vec::new()))
        .lock()
        .unwrap();
    if let Some(t) = v.iter().find(|t| ***t == value) {
        return t;
    }
    let t: &'static T = Box::leak(Box::new(value));
    v.push(t);
    t
}

/// A type of the host's prelude (`host type Item: asset(item)`), by its index there.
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
    /// How often (`2/s`), a second [T5]. One over a rate is a time.
    Rate,
    /// A point in real-world time (`now()`), in milliseconds since 1970 UTC [A8].
    Moment,
    /// A struct value [A4].
    Struct(&'static StructTy),
    /// A value of an enum whose cases carry values [A3].
    Payload(&'static PayloadTy),
    /// A trait, as a parameter's type: any struct offering it, the function
    /// instantiated for each [X3]. By its index in the prelude's traits.
    Trait(u16),
    /// A thing that offers a trait, whatever mod it is from (`thing: Freezable`):
    /// an entity and the component on it that offers the trait, by reference [X3].
    /// Only what the trait promises can be called on it. By the trait's index in
    /// the prelude's traits.
    Thing(u16),
    /// A list of them (`[Freezable]`): what a query gives [T3].
    List(&'static Ty),
    /// A map from keys to values (`[int: Listing]`), in the order its entries were
    /// added [A5]: the key's type, then the value's.
    Map(&'static (Ty, Ty)),
    /// A range of ints or of a float or quantity (`1..20`, `0 until n`, `1s..3s`),
    /// by what it counts [T4]. No type is written for one: a local holds it, and
    /// `in`, `for` and `random(in:)` take it.
    Range(&'static Ty),
    Entity,
    Player,
    /// Another type of the host's prelude.
    Host(HostTy),
    /// An enum of the host's prelude, by its index there.
    Enum(u16),
    /// A component of the mod (what a `needs` names), by its index in the mod.
    Component(u16),
    /// A component of the mod on another entity (`player.CoinPurse`), by its index:
    /// carried as that entity.
    Remote(u16),
    /// A conserved amount type of the mod (`pub amount Coins`), by its index: a
    /// value in flight (the host's `held`) [O7].
    Amount(u16),
    /// A paused call running alongside (`start f()`), by its task id [M3].
    Task,
    /// A value that may be missing (`Task?`, `Team?`) [F1].
    Opt(&'static Ty),
    /// `none` before the context says what it is missing.
    None,
    Unit,
    /// A mistake already reported: every check accepts it, so one mistake gives one
    /// error.
    Error,
}

impl Ty {
    /// A built-in type written in source: `int`, `Player`. Host and component types are
    /// looked up by the checker.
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
            "rate" => Ty::Rate,
            "Moment" => Ty::Moment,
            "Entity" => Ty::Entity,
            "Player" => Ty::Player,
            "Task" => Ty::Task,
            // A player or a team: the entity that holds their components (the
            // body, or the team's own) [Q4, rung 13].
            "Holder" => Ty::Entity,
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
        use std::sync::{Mutex, OnceLock};
        static TYPES: OnceLock<Mutex<Vec<&'static Ty>>> = OnceLock::new();
        if let Ty::Opt(_) | Ty::Error = inner {
            return inner;
        }
        let mut v = TYPES.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap();
        if let Some(t) = v.iter().find(|t| ***t == inner) {
            return Ty::Opt(t);
        }
        let t: &'static Ty = Box::leak(Box::new(inner));
        v.push(t);
        Ty::Opt(t)
    }

    /// `[T]`. List types are interned, so a type stays `Copy`.
    pub fn list(item: Ty) -> Ty {
        static TYPES: std::sync::OnceLock<std::sync::Mutex<Vec<&'static Ty>>> =
            std::sync::OnceLock::new();
        if item.is_error() {
            return item;
        }
        Ty::List(intern(&TYPES, item))
    }

    /// `[K: V]`. Map types are interned, so a type stays `Copy`.
    pub fn map(key: Ty, value: Ty) -> Ty {
        static TYPES: std::sync::OnceLock<std::sync::Mutex<Vec<&'static (Ty, Ty)>>> =
            std::sync::OnceLock::new();
        if key.is_error() || value.is_error() {
            return Ty::Error;
        }
        Ty::Map(intern(&TYPES, (key, value)))
    }

    /// A range of `of`: ints, or a float or quantity. Range types are interned, so
    /// a type stays `Copy` [T4].
    pub fn range(of: Ty) -> Ty {
        static TYPES: std::sync::OnceLock<std::sync::Mutex<Vec<&'static Ty>>> =
            std::sync::OnceLock::new();
        if of.is_error() {
            return of;
        }
        Ty::Range(intern(&TYPES, of))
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

    /// Whether a value of this type can't be copied, only handed over, and can't
    /// vanish [A6, A9]: an amount, an item stack, and a struct or optional holding
    /// one.
    pub fn is_unique(self) -> bool {
        match self {
            Ty::Amount(_) => true,
            Ty::Host(h) => h.repr == Repr::Stack,
            Ty::Opt(t) => t.is_unique(),
            Ty::Struct(s) => s.fields.iter().any(|(_, t)| t.is_unique()),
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

    /// A struct type, interned.
    pub fn strukt(s: StructTy) -> Ty {
        static TYPES: std::sync::OnceLock<std::sync::Mutex<Vec<&'static StructTy>>> =
            std::sync::OnceLock::new();
        Ty::Struct(intern(&TYPES, s))
    }

    /// An enum with values in its cases, interned.
    pub fn payload(p: PayloadTy) -> Ty {
        static TYPES: std::sync::OnceLock<std::sync::Mutex<Vec<&'static PayloadTy>>> =
            std::sync::OnceLock::new();
        Ty::Payload(intern(&TYPES, p))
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
            Ty::Angle | Ty::Time | Ty::Distance | Ty::Speed | Ty::Rate
        )
    }

    /// A float underneath: plain floats and quantities.
    pub fn is_floating(self) -> bool {
        matches!(
            self,
            Ty::Float | Ty::Angle | Ty::Time | Ty::Distance | Ty::Speed | Ty::Rate
        )
    }

    /// Whether `none` of `T?` is a value `T` never takes (a task id of 0, an enum
    /// case of -1, a placed thing's id of 0), so `T?` is carried as a `T`. Any other
    /// optional carries whether it is there first [F1].
    pub fn has_niche(self) -> bool {
        match self {
            Ty::Task | Ty::Enum(_) => true,
            Ty::Host(h) => matches!(h.repr, Repr::Placed | Repr::Unit),
            _ => false,
        }
    }

    /// Whether a value of type `self` may stand where `want` is expected. A `Player` is
    /// an `Entity` (its body), and anything goes with an earlier error.
    pub fn fits(self, want: Ty) -> bool {
        self == want
            || self.is_error()
            || want.is_error()
            || (self == Ty::Player && want == Ty::Entity)
            // A placed thing or a team is an entity by its lasting id [M1, M6].
            || (matches!(self, Ty::Host(h) if h.repr == Repr::Placed) && want == Ty::Entity)
            || (self == Ty::None && matches!(want, Ty::Opt(_)))
            || want.inner().is_some_and(|w| self.fits(w))
    }
}

/// Names for messages, which need the prelude's and the mod's names.
pub trait Names {
    fn host_type_name(&self, id: u16) -> String;
    fn enum_name(&self, id: u16) -> String;
    fn component_name(&self, id: u16) -> String;
    fn amount_name(&self, id: u16) -> String;
    fn trait_name(&self, id: u16) -> String {
        format!("trait {id}")
    }
}

impl Ty {
    /// The type's name: `int`, `Player`, `Item`, `Hinge`.
    pub fn name(self, n: &dyn Names) -> String {
        match self {
            Ty::Host(h) => n.host_type_name(h.id),
            Ty::Enum(e) => n.enum_name(e),
            Ty::Component(c) | Ty::Remote(c) => n.component_name(c),
            Ty::Amount(a) => n.amount_name(a),
            Ty::Trait(t) | Ty::Thing(t) => n.trait_name(t),
            Ty::List(t) => format!("[{}]", t.name(n)),
            Ty::Map(kv) => format!("[{}: {}]", kv.0.name(n), kv.1.name(n)),
            Ty::Opt(t) => format!("{}?", t.name(n)),
            Ty::Range(t) => format!("range of {}s", t.name(n)),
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
                if name.starts_with("engine's ") {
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
            Ty::Entity => "an Entity".into(),
            Ty::Angle => "an angle".into(),
            Ty::Unit => "nothing".into(),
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
            Ty::Rate => "rate",
            Ty::Moment => "Moment",
            Ty::Struct(s) => return f.write_str(&s.name),
            Ty::Payload(p) => return f.write_str(&p.name),
            Ty::Trait(_) | Ty::Thing(_) => "{trait}",
            Ty::List(t) => return write!(f, "[{t}]"),
            Ty::Map(kv) => return write!(f, "[{}: {}]", kv.0, kv.1),
            Ty::Range(t) => return write!(f, "range of {t}s"),
            Ty::Entity => "Entity",
            Ty::Player => "Player",
            Ty::Host(_) => "{host type}",
            Ty::Enum(_) => "{enum}",
            Ty::Component(_) | Ty::Remote(_) => "{component}",
            Ty::Amount(_) => "{amount}",
            Ty::Task => "Task",
            Ty::Opt(t) => return write!(f, "{t}?"),
            Ty::None => "none",
            Ty::Unit => "nothing",
            Ty::Error => "{unknown}",
        })
    }
}
