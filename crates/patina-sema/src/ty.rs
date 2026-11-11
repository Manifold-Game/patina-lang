//! Types as the checker knows them.

use std::fmt;

use patina_host::SurfaceTy;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    Bool,
    /// Internal text [C11].
    Str,
    /// Player-facing text [C11].
    Text,
    Entity,
    Player,
    Unit,
    /// A mistake already reported: every check accepts it, so one mistake gives one
    /// error.
    Error,
}

impl Ty {
    pub fn from_surface(s: SurfaceTy) -> Ty {
        match s {
            SurfaceTy::Int => Ty::Int,
            SurfaceTy::Bool => Ty::Bool,
            SurfaceTy::Str => Ty::Str,
            SurfaceTy::Text => Ty::Text,
            SurfaceTy::Entity => Ty::Entity,
            SurfaceTy::Player => Ty::Player,
            SurfaceTy::Unit => Ty::Unit,
        }
    }

    pub fn to_surface(self) -> Option<SurfaceTy> {
        Some(match self {
            Ty::Int => SurfaceTy::Int,
            Ty::Bool => SurfaceTy::Bool,
            Ty::Str => SurfaceTy::Str,
            Ty::Text => SurfaceTy::Text,
            Ty::Entity => SurfaceTy::Entity,
            Ty::Player => SurfaceTy::Player,
            Ty::Unit => SurfaceTy::Unit,
            Ty::Error => return None,
        })
    }

    /// A type written in source: `int`, `Player`.
    pub fn from_name(name: &str) -> Option<Ty> {
        Some(match name {
            "int" => Ty::Int,
            "bool" => Ty::Bool,
            "string" => Ty::Str,
            "text" => Ty::Text,
            "Entity" => Ty::Entity,
            "Player" => Ty::Player,
            _ => return None,
        })
    }

    /// With an article, for messages: "an int", "a Player".
    pub fn a(self) -> String {
        match self {
            Ty::Int => "an int".into(),
            Ty::Entity => "an Entity".into(),
            Ty::Unit => "nothing".into(),
            other => format!("a {other}"),
        }
    }

    pub fn is_error(self) -> bool {
        self == Ty::Error
    }

    /// Whether a value of type `self` may stand where `want` is expected. A `Player` is
    /// an `Entity` (its body), and anything goes with an earlier error.
    pub fn fits(self, want: Ty) -> bool {
        self == want
            || self.is_error()
            || want.is_error()
            || (self == Ty::Player && want == Ty::Entity)
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Ty::Int => "int",
            Ty::Bool => "bool",
            Ty::Str => "string",
            Ty::Text => "text",
            Ty::Entity => "Entity",
            Ty::Player => "Player",
            Ty::Unit => "nothing",
            Ty::Error => "{unknown}",
        })
    }
}
