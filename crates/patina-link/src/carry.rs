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
//! A var that holds a struct is carried **field by field**, each field by its name
//! as a var is (kept, widened or started again; a new field starts at its starting
//! value, a field gone is dropped), and a struct a field holds the same way. A var
//! or a field that holds an enum is carried **by its case's name**: a saved case
//! the new build's enum still has is kept, with its fields carried by name when it
//! carries values, and a case it lost starts again. A case renamed (`rain was
//! drizzle`) takes a value saved under an old name. A struct or an enum is the
//! same type in two builds when it has the same name ([`saved_type`]), or the new
//! one was the old one's (`struct Gather was Collect`), whether or not its cases
//! carry values.
//!
//! What a list, a map or an optional holds is compared deeply ([`deep`]): a struct
//! by its fields' names and types, an enum by its cases, in order. A list of a
//! struct given a field is another type, and its var starts again.
//!
//! A paused call goes on in the new build when the new build has the wait it is
//! stopped at, and every wait of the calls it is inside: the same function, the
//! same place in it, the same locals (M4). Else it is dropped ([`paused_dropped`]).
//!
//! A var that **keeps conserved amounts** (a stock, a unique value, a map or struct
//! of them) keeps them in the host's ledger, not in the saved state: its cells are
//! named by the unit and the var (`Bank.vault`, `Bank.sales/7`). A swap that renames
//! it with `was` moves its cells to the new name; one that drops it, its unit, or
//! changes it so it starts again would leave the amounts where no var names them,
//! and the host refuses it ([`cell_moves`]; the compiler's P0975 says it first).

use patina_sema::{HostPrelude, Ty, UnitSig};

/// A unit's vars as another build reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitShape {
    /// The unit's name: state goes to the unit of the same name.
    pub name: String,
    /// Its vars, in order.
    pub vars: Vec<VarShape>,
}

/// A var, or a struct's field, as another build reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarShape {
    pub name: String,
    /// Its old names, newest first (none for a field).
    pub was: Vec<String>,
    /// The type it is saved as ([`saved_type`]).
    pub ty: String,
    /// The saved types it takes, its own first, and how ([`sources`]).
    pub takes: Vec<(String, Carry)>,
    /// What it holds that is carried by name: a struct's fields or an enum's cases.
    pub inside: Inside,
    /// Whether it keeps conserved amounts in the host's ledger ([`keeps`]).
    pub keeps: bool,
}

/// The parts of a value that another build carries by name ([`VarShape::inside`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inside {
    /// None: the value is carried whole.
    Whole,
    /// A struct's fields, in order.
    Fields(Vec<VarShape>),
    /// An enum's cases, in order.
    Cases(Vec<CaseShape>),
}

/// An enum's case, as another build reads it ([`Inside::Cases`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseShape {
    pub name: String,
    /// Its old names, newest first (`storm was [gale, squall]`): a value saved as
    /// one of them is this case.
    pub was: Vec<String>,
    /// The values it carries, as fields (none for a plain enum's case).
    pub fields: Vec<VarShape>,
}

impl CaseShape {
    /// Whether a value saved as case `saved` is this one: by its name or an old one.
    pub fn takes(&self, saved: &str) -> bool {
        self.name == saved || self.was.iter().any(|w| w == saved)
    }
}

/// The old names of case `case` of enum `enum_name` (`rain was drizzle`), newest
/// first.
pub fn case_was(prelude: &HostPrelude, enum_name: &str, case: &str) -> Vec<String> {
    prelude
        .case_were
        .iter()
        .find(|(e, c, _)| e == enum_name && c == case)
        .map(|(_, _, was)| was.clone())
        .unwrap_or_default()
}

/// The old names of struct `name` (`struct Gather was Collect`), newest first.
fn struct_was(prelude: &HostPrelude, name: &str) -> Vec<String> {
    prelude
        .struct_were
        .iter()
        .find(|(s, _)| s == name)
        .map(|(_, was)| was.clone())
        .unwrap_or_default()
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
    /// A case renamed: a value saved as `from` is case `case` now.
    CaseRenamed {
        unit: String,
        var: String,
        case: String,
        from: String,
    },
    /// An enum the new build gave no case `case`: a value saved as it starts again.
    CaseDropped {
        unit: String,
        var: String,
        case: String,
    },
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
                | Carried::CaseDropped { .. }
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
            Carried::CaseRenamed {
                unit,
                var,
                case,
                from,
            } => format!("`{unit}.{var}` saved as `{from}` is `{case}` now"),
            Carried::CaseDropped { unit, var, case } => {
                format!("`{unit}.{var}` can't be `{case}` now: a saved `{case}` starts again")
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

/// The type a value of `ty` is saved as, which another build compares: a struct's
/// or an enum's kind and name (`struct Post`, `enum Mood`, an optional one's with
/// `?`), its parts carried by name ([`crate::state::keyed`]), so an enum whose
/// cases come to carry values is the same type; anything else written deeply
/// ([`deep`]).
pub fn saved_type(ty: Ty, prelude: &HostPrelude) -> String {
    match ty {
        Ty::Struct(s) => format!("struct {}", s.name),
        Ty::Payload(p) => format!("enum {}", p.name),
        Ty::Enum(i) => match prelude.enums.get(usize::from(i)) {
            Some(e) => format!("enum {}", e.name),
            None => ty.to_string(),
        },
        Ty::Opt(t) if crate::state::keyed::keyed(*t) => format!("{}?", saved_type(*t, prelude)),
        other => deep(other, prelude),
    }
}

/// The saved types ([`saved_type`]) a var of type `ty` takes, and how: its own as
/// it is (a struct's or an enum's parts by name); an `int` into a `float`; a `T`
/// into a `T?`.
pub fn sources(ty: Ty, prelude: &HostPrelude) -> Vec<(String, Carry)> {
    let mut out: Vec<(String, Carry)> = saved_types(ty, prelude)
        .into_iter()
        .map(|t| (t, Carry::Same))
        .collect();
    if ty == Ty::Float {
        out.push((Ty::Int.to_string(), Carry::IntToFloat));
    }
    if let Ty::Opt(t) = ty {
        out.extend(
            saved_types(*t, prelude)
                .into_iter()
                .map(|t| (t, Carry::Optional)),
        );
    }
    out
}

/// The saved types ([`saved_type`]) that are `ty` as it is: its own, then, for a
/// struct renamed (`struct Gather was Collect`) or an optional one, those of its old
/// names, newest first.
fn saved_types(ty: Ty, prelude: &HostPrelude) -> Vec<String> {
    let mut out = vec![saved_type(ty, prelude)];
    let (s, optional) = match ty {
        Ty::Struct(s) => (s, ""),
        Ty::Opt(t) => match *t {
            Ty::Struct(s) => (s, "?"),
            _ => return out,
        },
        _ => return out,
    };
    out.extend(
        struct_was(prelude, &s.name)
            .into_iter()
            .map(|old| format!("struct {old}{optional}")),
    );
    out
}

/// What of a value of `ty` is carried by name: a struct's fields, an enum's cases
/// (an optional one's too, for the `T` it was saved as).
fn inside(ty: Ty, prelude: &HostPrelude) -> Inside {
    let fields = |fs: &[(String, Ty)]| -> Vec<VarShape> {
        fs.iter()
            .map(|(n, t)| VarShape::of(n, &[], *t, prelude))
            .collect()
    };
    match ty {
        Ty::Struct(s) => Inside::Fields(fields(&s.fields)),
        Ty::Payload(p) => Inside::Cases(
            p.cases
                .iter()
                .map(|(c, fs)| CaseShape {
                    name: c.clone(),
                    was: case_was(prelude, &p.name, c),
                    fields: fields(fs),
                })
                .collect(),
        ),
        Ty::Enum(i) => Inside::Cases(
            prelude
                .enums
                .get(usize::from(i))
                .map(|e| {
                    e.cases
                        .iter()
                        .map(|c| CaseShape {
                            name: c.clone(),
                            was: case_was(prelude, &e.name, c),
                            fields: Vec::new(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        ),
        Ty::Opt(t) => inside(*t, prelude),
        _ => Inside::Whole,
    }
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
                .map(|v| VarShape::of(&v.name, &v.was, v.ty, prelude))
                .collect(),
        }
    }
}

impl VarShape {
    /// A var (or a field) `name`, once `was`, of type `ty`, its types read in
    /// `prelude`.
    pub fn of(name: &str, was: &[String], ty: Ty, prelude: &HostPrelude) -> VarShape {
        VarShape {
            name: name.to_string(),
            was: was.to_vec(),
            ty: saved_type(ty, prelude),
            takes: sources(ty, prelude),
            inside: inside(ty, prelude),
            keeps: keeps(ty),
        }
    }

    /// How it takes a value saved as `saved`'s, if it does.
    pub fn how(&self, saved: &VarShape) -> Option<Carry> {
        self.takes
            .iter()
            .find(|(t, _)| *t == saved.ty)
            .map(|(_, c)| *c)
    }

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
            let renamed = (saved.name != v.name).then(|| saved.name.clone());
            one(&unit, var, (saved, v), renamed, &mut out);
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

/// What becomes of one var or field (`var`, a path such as `pos.z` for a field)
/// saved as `saved` and read as `v`, `renamed` when it was saved under an old name.
fn one(
    unit: &str,
    var: String,
    (saved, v): (&VarShape, &VarShape),
    renamed: Option<String>,
    out: &mut Vec<Carried>,
) {
    let unit = unit.to_string();
    match v.how(saved) {
        Some(Carry::Same) => {
            if renamed.is_some() {
                out.push(Carried::Kept {
                    unit: unit.clone(),
                    var: var.clone(),
                    from: renamed,
                });
            }
            parts(&unit, &var, (&saved.inside, &v.inside), out);
        }
        Some(_) => {
            out.push(Carried::Widened {
                unit: unit.clone(),
                var: var.clone(),
                from: saved.ty.clone(),
                to: v.ty.clone(),
            });
            parts(&unit, &var, (&saved.inside, &v.inside), out);
        }
        None => out.push(Carried::Reset {
            unit,
            var,
            from: saved.ty.clone(),
            to: v.ty.clone(),
        }),
    }
}

/// What becomes of the parts a value carries by name: a struct's fields, an enum's
/// cases and their fields.
fn parts(unit: &str, var: &str, (old, new): (&Inside, &Inside), out: &mut Vec<Carried>) {
    match (old, new) {
        (Inside::Fields(o), Inside::Fields(n)) => fields(unit, var, (o, n), out),
        (Inside::Cases(o), Inside::Cases(n)) => {
            for saved in o {
                let case = &saved.name;
                // By its name, else as the case it was renamed to.
                let now = n
                    .iter()
                    .find(|c| c.name == *case)
                    .or_else(|| n.iter().find(|c| c.takes(case)));
                match now {
                    Some(now) => {
                        if now.name != *case {
                            out.push(Carried::CaseRenamed {
                                unit: unit.to_string(),
                                var: var.to_string(),
                                case: now.name.clone(),
                                from: case.clone(),
                            });
                        }
                        fields(
                            unit,
                            &format!("{var}.{}", now.name),
                            (&saved.fields, &now.fields),
                            out,
                        )
                    }
                    None => out.push(Carried::CaseDropped {
                        unit: unit.to_string(),
                        var: var.to_string(),
                        case: case.clone(),
                    }),
                }
            }
        }
        _ => {}
    }
}

/// What becomes of each field of `old` in `new`, by name.
fn fields(unit: &str, var: &str, (old, new): (&[VarShape], &[VarShape]), out: &mut Vec<Carried>) {
    for v in new {
        let path = format!("{var}.{}", v.name);
        match old.iter().find(|o| o.name == v.name) {
            Some(saved) => one(unit, path, (saved, v), None, out),
            None => out.push(Carried::Added {
                unit: unit.to_string(),
                var: path,
            }),
        }
    }
    for gone in old.iter().filter(|o| !new.iter().any(|v| v.name == o.name)) {
        out.push(Carried::Dropped {
            unit: unit.to_string(),
            var: format!("{var}.{}", gone.name),
        });
    }
}

/// Whether a var of type `ty` keeps conserved amounts in the host's ledger: a
/// conserved or unique value, or a map, struct, optional or list that holds one.
pub fn keeps(ty: Ty) -> bool {
    match ty {
        Ty::Map(kv) => keeps(kv.1),
        t => t.is_unique(),
    }
}

/// A var's ledger cells renamed by a swap ([`cell_moves`]): the cell `from` and every
/// cell under it (`from/<key>…`) are named `to` (`to/<key>…`) from now on. Both are
/// the module's own names (`Bank.purse`); a host that runs several mods puts its
/// own prefix before each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellMove {
    pub from: String,
    pub to: String,
}

/// What a swap from `old` to `new` does to the vars that keep conserved amounts:
/// the cells it moves, a var renamed with `was` by each; or, when it would lose
/// amounts, why the host refuses it. A keeping var dropped, its unit dropped, or
/// changed so it starts again leaves its cells where no var names them (P0975).
pub fn cell_moves(old: &[UnitShape], new: &[UnitShape]) -> Result<Vec<CellMove>, Vec<String>> {
    let (mut moves, mut lost) = (Vec::new(), Vec::new());
    for o in old {
        let kept: Vec<&VarShape> = o.vars.iter().filter(|v| v.keeps).collect();
        if kept.is_empty() {
            continue;
        }
        let Some(u) = new.iter().find(|u| u.name == o.name) else {
            let names: Vec<String> = kept.iter().map(|v| format!("`{}`", v.name)).collect();
            lost.push(format!(
                "`{}` keeps conserved amounts in {}, and this build drops the unit: they can't leave the mod's hands (P0975)",
                o.name,
                names.join(", ")
            ));
            continue;
        };
        for saved in kept {
            let cell = format!("{}.{}", o.name, saved.name);
            let reader = u.vars.iter().find(|v| v.saved_in(o) == Some(saved));
            match reader {
                None => lost.push(format!(
                    "`{cell}` keeps conserved amounts, and this build drops it: they can't leave the mod's hands (P0975)"
                )),
                Some(v) if v.how(saved).is_none() || !v.keeps => lost.push(format!(
                    "`{cell}` keeps conserved amounts, and this build makes it `{}`, which starts again: they can't leave the mod's hands (P0975)",
                    v.ty
                )),
                Some(v) if v.name != saved.name => moves.push(CellMove {
                    from: cell,
                    to: format!("{}.{}", u.name, v.name),
                }),
                Some(_) => {}
            }
        }
    }
    if lost.is_empty() {
        Ok(moves)
    } else {
        Err(lost)
    }
}
