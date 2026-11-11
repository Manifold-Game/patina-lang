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
            "Entity" => Ty::Entity,
            "Player" => Ty::Player,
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

    /// What a `T?` holds when it isn't `none`.
    pub fn inner(self) -> Option<Ty> {
        match self {
            Ty::Opt(t) => Some(*t),
            _ => None,
        }
    }

    /// A number with a unit.
    pub fn is_quantity(self) -> bool {
        matches!(self, Ty::Angle | Ty::Time | Ty::Distance)
    }

    /// A float underneath: plain floats and quantities.
    pub fn is_floating(self) -> bool {
        matches!(self, Ty::Float | Ty::Angle | Ty::Time | Ty::Distance)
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
}

impl Ty {
    /// The type's name: `int`, `Player`, `Item`, `Hinge`.
    pub fn name(self, n: &dyn Names) -> String {
        match self {
            Ty::Host(h) => n.host_type_name(h.id),
            Ty::Enum(e) => n.enum_name(e),
            Ty::Component(c) | Ty::Remote(c) => n.component_name(c),
            Ty::Amount(a) => n.amount_name(a),
            Ty::Opt(t) => format!("{}?", t.name(n)),
            other => other.to_string(),
        }
    }

    /// With an article, for messages: "an int", "a Player", "an Item".
    pub fn a_named(self, n: &dyn Names) -> String {
        match self {
            Ty::Unit => "nothing".into(),
            _ => {
                let name = self.name(n);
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
