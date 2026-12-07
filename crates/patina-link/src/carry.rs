//! What a unit's saved vars become in another build of it: the rule a build's state
//! decoder follows ([`crate::state`]), and the notes a host shows when it loads
//! state saved by an older build, or swaps a running mod's code ([`carry`]).
//!
//! A var is carried **by name**: its own, or one of its old names (`var load = 0.0
//! was items`, newest first). A saved value of the same type is kept as it was. Two
//! changes of type widen it: a whole number into a `float`, and a `T` into a `T?`.
//! Any other change starts the var again at its starting value, and the host is
//! told. A var the saved state doesn't have starts at its starting value; a saved
//! var no var of the new build names is dropped.
//!
//! Types are compared deeply ([`deep`]): a struct by its fields' names and types, an
//! enum by its cases, in order. A struct given a field, or an enum a case, is
//! another type, and its var starts again.
//!
//! A paused call goes on in the new build when the new build has the wait it is
//! stopped at, and every wait of the calls it is inside: the same function, the
//! same place in it, the same locals (M4). Else it is dropped ([`paused_dropped`]).

use patina_sema::{HostPrelude, Ty, UnitSig};

/// A unit's vars as another build reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitShape {
    /// The unit's name: state goes to the unit of the same name.
    pub name: String,
    /// Its vars, in order.
    pub vars: Vec<VarShape>,
}

/// A var as another build reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarShape {
    pub name: String,
    /// Its old names, newest first.
    pub was: Vec<String>,
    /// Its type, deeply ([`deep`]).
    pub ty: String,
    /// The saved types it takes, its own first, and how ([`sources`]).
    pub takes: Vec<(String, Carry)>,
}

/// How a saved value becomes a var's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    /// As it is: the same type.
    Same,
    /// A whole number made a `float`.
    IntToFloat,
    /// A `T` made a `T?` that holds it.
    Optional,
}

/// What became of one var, or one unit, when a build read state saved by another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    /// Kept as it was, by its name or (`from`) an old name.
    Kept {
        unit: String,
        var: String,
        from: Option<String>,
    },
    /// Kept and widened (`int` to `float`, `T` to `T?`).
    Widened {
        unit: String,
        var: String,
        from: String,
        to: String,
    },
    /// Saved as a type it doesn't take: started again at its starting value.
    Reset {
        unit: String,
        var: String,
        from: String,
        to: String,
    },
    /// New: starts at its starting value.
    Added { unit: String, var: String },
    /// Saved, and no var of the new build names it: its value is gone.
    Dropped { unit: String, var: String },
    /// A unit the saved state has and the new build doesn't: its values are gone.
    UnitDropped { unit: String },
    /// A function whose waits the new build changed: a call paused in it is dropped.
    PausedDropped { function: String },
}

/// A wait a paused call may be stopped at: its function, its place in it, and the
/// layout of the function's locals there ([`patina_ir::lower::WaitSite`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitShape {
    /// The function's name (`Baker.knead`).
    pub function: String,
    pub site: u32,
    pub layout: u64,
}

impl WaitShape {
    /// The wait sites of `bodies`, as they are lowered.
    pub fn of<'b>(
        bodies: impl IntoIterator<Item = &'b patina_ir::lower::Lowered>,
    ) -> Vec<WaitShape> {
        bodies
            .into_iter()
            .flat_map(|b| &b.sites_wait)
            .map(|w| WaitShape {
                function: w.function_name.clone(),
                site: w.site,
                layout: w.layout,
            })
            .collect()
    }
}

/// The functions of `old` with a wait `new` doesn't have, once each: a call paused
/// there is dropped when `new` takes over.
pub fn paused_dropped(old: &[WaitShape], new: &[WaitShape]) -> Vec<Carried> {
    let mut out: Vec<Carried> = Vec::new();
    for w in old.iter().filter(|w| !new.contains(w)) {
        let note = Carried::PausedDropped {
            function: w.function.clone(),
        };
        if !out.contains(&note) {
            out.push(note);
        }
    }
    out
}

impl Carried {
    /// Whether a saved value was lost: a var started again or dropped, or a unit
    /// dropped.
    pub fn loses(&self) -> bool {
        matches!(
            self,
            Carried::Reset { .. }
                | Carried::Dropped { .. }
                | Carried::UnitDropped { .. }
                | Carried::PausedDropped { .. }
        )
    }

    /// The note, as a host shows it: `` `Counter.n` was an `int` and is a `float`:
    /// kept as `float` ``.
    pub fn message(&self) -> String {
        match self {
            Carried::Kept {
                unit,
                var,
                from: None,
            } => format!("`{unit}.{var}` kept"),
            Carried::Kept {
                unit,
                var,
                from: Some(old),
            } => format!("`{unit}.{var}` kept the value of `{old}`"),
            Carried::Widened {
                unit,
                var,
                from,
                to,
            } => {
                format!("`{unit}.{var}` was `{from}` and is `{to}`: its value is kept")
            }
            Carried::Reset {
                unit,
                var,
                from,
                to,
            } => format!(
                "`{unit}.{var}` was `{from}` and is `{to}`, which can't hold it: it starts again"
            ),
            Carried::Added { unit, var } => {
                format!("`{unit}.{var}` is new: it starts at its starting value")
            }
            Carried::Dropped { unit, var } => {
                format!("`{unit}.{var}` is gone: its value is dropped")
            }
            Carried::UnitDropped { unit } => format!("`{unit}` is gone: its values are dropped"),
            Carried::PausedDropped { function } => {
                format!("`{function}` changed around a wait: a call paused in it is dropped")
            }
        }
    }
}

/// `ty` written deeply: what two builds compare. A struct and an enum whose cases
/// carry values give their fields, an enum its cases, a list, a map and an optional
/// what they hold; anything else is written as a script writes it.
pub fn deep(ty: Ty, prelude: &HostPrelude) -> String {
    match ty {
        Ty::Struct(s) => {
            let fields: Vec<String> = s
                .fields
                .iter()
                .map(|(n, t)| format!("{n}: {}", deep(*t, prelude)))
                .collect();
            format!("{} {{ {} }}", s.name, fields.join(", "))
        }
        Ty::Payload(p) => {
            let cases: Vec<String> = p
                .cases
                .iter()
                .map(|(c, fields)| {
                    let fs: Vec<String> = fields
                        .iter()
                        .map(|(n, t)| format!("{n}: {}", deep(*t, prelude)))
                        .collect();
                    format!("{c}({})", fs.join(", "))
                })
                .collect();
            format!("{} {{ {} }}", p.name, cases.join(" | "))
        }
        Ty::Enum(i) => match prelude.enums.get(usize::from(i)) {
            Some(e) => format!("{} {{ {} }}", e.name, e.cases.join(" | ")),
            None => ty.to_string(),
        },
        Ty::Opt(t) => format!("{}?", deep(*t, prelude)),
        Ty::List(t) => format!("[{}]", deep(*t, prelude)),
        Ty::Map(kv) => format!("[{}: {}]", deep(kv.0, prelude), deep(kv.1, prelude)),
        other => other.to_string(),
    }
}

/// The saved types a var of type `ty` takes, and how: its own as it is; an `int`
/// into a `float`; a `T` into a `T?`.
pub fn sources(ty: Ty, prelude: &HostPrelude) -> Vec<(String, Carry)> {
    let mut out = vec![(deep(ty, prelude), Carry::Same)];
    if ty == Ty::Float {
        out.push((Ty::Int.to_string(), Carry::IntToFloat));
    }
    if let Ty::Opt(t) = ty {
        out.push((deep(*t, prelude), Carry::Optional));
    }
    out
}

/// The key a name or a deep type is written under in saved state: its FNV-1a hash.
pub fn key(text: &str) -> u64 {
    patina_host::fnv1a(text.as_bytes(), patina_host::FNV_OFFSET)
}

impl UnitShape {
    /// `unit`'s shape, its types read in `prelude`.
    pub fn of(unit: &UnitSig, prelude: &HostPrelude) -> UnitShape {
        UnitShape {
            name: unit.name.clone(),
            vars: unit
                .vars
                .iter()
                .map(|v| VarShape {
                    name: v.name.clone(),
                    was: v.was.clone(),
                    ty: deep(v.ty, prelude),
                    takes: sources(v.ty, prelude),
                })
                .collect(),
        }
    }
}

impl VarShape {
    /// The saved var it reads in `old` (by its name, else its old names, newest
    /// first), and the name it was saved under.
    pub fn saved_in<'o>(&self, old: &'o UnitShape) -> Option<&'o VarShape> {
        std::iter::once(&self.name)
            .chain(&self.was)
            .find_map(|n| old.vars.iter().find(|v| &v.name == n))
    }
}

/// What becomes of each var of `old` (the build that saved the state) in `new`, unit
/// by unit as `new` orders them, then the units `new` doesn't have. A var kept as it
/// was under its own name says nothing.
pub fn carry(old: &[UnitShape], new: &[UnitShape]) -> Vec<Carried> {
    let mut out = Vec::new();
    for u in new {
        let was = old.iter().find(|o| o.name == u.name);
        for v in &u.vars {
            let (unit, var) = (u.name.clone(), v.name.clone());
            let Some(saved) = was.and_then(|o| v.saved_in(o)) else {
                out.push(Carried::Added { unit, var });
                continue;
            };
            let from = saved.ty.clone();
            let renamed = (saved.name != v.name).then(|| saved.name.clone());
            match v
                .takes
                .iter()
                .find(|(t, _)| *t == saved.ty)
                .map(|(_, c)| *c)
            {
                Some(Carry::Same) if renamed.is_none() => {}
                Some(Carry::Same) => out.push(Carried::Kept {
                    unit,
                    var,
                    from: renamed,
                }),
                Some(_) => out.push(Carried::Widened {
                    unit,
                    var,
                    from,
                    to: v.ty.clone(),
                }),
                None => out.push(Carried::Reset {
                    unit,
                    var,
                    from,
                    to: v.ty.clone(),
                }),
            }
        }
        if let Some(o) = was {
            for gone in o
                .vars
                .iter()
                .filter(|s| !u.vars.iter().any(|v| v.saved_in(o) == Some(*s)))
            {
                out.push(Carried::Dropped {
                    unit: u.name.clone(),
                    var: gone.name.clone(),
                });
            }
        }
    }
    for o in old.iter().filter(|o| !new.iter().any(|u| u.name == o.name)) {
        if !o.vars.is_empty() {
            out.push(Carried::UnitDropped {
                unit: o.name.clone(),
            });
        }
    }
    out
}
