//! What a save does to a running game: the host's live reload of a mod's state. Each
//! build is compared with the code the game runs, and an edit the host can't apply
//! live, or one that loses saved values, is reported at its line before the package
//! is written, so `patina watch` says it first. Messages name the host's things in its
//! profile's words ([`patina_sema::surface::Words::noun`]).
//!
//! | The edit | The host | Here |
//! |---|---|---|
//! | a new unit, or a unit's first replicated var or first setting (a new part) | adds it live where it says `reload_adds_units`; before that, refuses: needs a restart | nothing; before that flag, warning `P0970` at the unit or member |
//! | a part that starts or stops being sent to local machines (rollback code reaches a unit's settings, or no longer does) | refuses: its replication changed, needs a restart | warning `P0970` at the unit |
//! | a node added to or dropped from the mod's permissions | re-approves it live where it says `reload_reapproves_uses`; before that, refuses: needs a restart | nothing; before that flag, warning `P0970` at the unit |
//! | a new conserved type | reads it at the next start | warning `P0970` at its declaration |
//! | a var moved to another audience (plain to replicated) | resets it on every copy | warning `P0971` at the var |
//! | a var's kind changed to one its values don't convert to, and no `upgrade` sets it | resets it on every copy | warning `P0971` at the var |
//! | a var's type changed and its kind did not (`time` to `float`), and no `upgrade` sets it | keeps the saved value as it is | warning `P0971` at the var |
//! | a var removed (no `was` names it) | drops its value from every copy | warning `P0972` at the unit |
//! | a unit removed (its script emptied, deleted or renamed away) | takes it off every carrier, its values with it | warning `P0972` at the file it was in |
//! | a var that holds conserved or unique values removed, or its unit removed | can't keep them | error `P0975`: they can't leave the mod's hands |
//! | such a var moved to another audience, or changed so it starts again | leaves them in cells no entry names | error `P0975` |
//! | a map whose value's struct changes which fields hold them, so its entries are kept in other cells | leaves what the old cells hold where no entry names it | error `P0975` |
//! | such a var renamed with `was` | moves its cells with it | applies live |
//! | a timer the host takes when the mod loads whose interval changed, or one taken away | keeps the timer it took at load | warning `P0970` at the timer or its unit |
//!
//! The host says what its development reload takes live with contract flags
//! ([`Live`]): a host without one is told the edit needs a restart.
//!
//! Everything else applies live: new vars start at their starting value, `was`
//! names carry values over, safe widenings convert, an `upgrade` runs on each copy.
//!
//! **What the game runs** is a [`ReloadShape`]: the shape of the last build that
//! reached it. `patina watch` keeps it in memory. Every unit the compiler builds
//! carries its own in a custom section ([`SECTION`]), so `patina build` reads it from
//! the component on the disk before it writes the next one: it is by construction the
//! shape of the code the host loads from that folder. The shape ledger is the
//! fallback for a component with no section; it is every part the mod ever had, so it
//! can't say what was removed.
//!
//! **Kinds, not names.** Whether a changed var keeps its value is decided on the
//! declared field kinds with the host's own rule ([`conversion`]), not on type names.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use patina_backend::ledger::{self, ShapeLedger};
use patina_backend::{SavedPart, belongs_to};
use patina_sema::items::snake;
use patina_sema::kinds::KindClass;
use patina_sema::surface::ModifierClass;
use patina_sema::{Diagnostic, Names, SavedKindRole, UnitSig};

/// The custom section a component carries its [`ReloadShape`] in.
pub const SECTION: &str = "patina:reload-shape";

/// The first line of the section's text; the number is the format's version. Only
/// this version is read: a component carrying another is read as carrying none.
const HEADER: &str = "patina-reload-shape 3";

/// A field of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldShape {
    pub name: String,
    /// Its type as written: `int`, `time`, `Phase`, `Pair?`.
    pub ty: String,
    /// Its declared kind, as the host spells it ([`patina_backend::PartKinds`]); `None` when not
    /// known (a ledger row from before kinds were recorded).
    pub kind: Option<String>,
    /// What one of a kind it holds, in cells of the engine's (`items`, or an amount
    /// in words: `coins`), when it holds any [A6]; `None` when it holds none, or
    /// it is not known (a shape from before this was recorded).
    pub holds: Option<String>,
    /// Which cells it keeps that in, when it holds some: the fields of its value
    /// that hold one, when each is kept in a cell of its own (`sales/7/item`, a
    /// struct holding more than one), or empty when the value's one is kept in the
    /// entry's cell (`sales/7`) [I5]. `None` when it holds none, or it is not known
    /// (a shape read from the ledger). Written as `@price,item` after what it holds,
    /// and only for cells of their own, so a shape without such a struct is the
    /// text it always was.
    pub cells: Option<Vec<String>>,
}

/// A type as a shape names it: its name, with no space in it (a shape's text is
/// words between spaces).
pub fn shape_ty(ty: patina_sema::Ty, names: &dyn Names) -> String {
    ty.name(names).replace(' ', "")
}

/// What one of a kind a var of type `ty` holds in the engine's cells, in words.
fn holds(ty: patina_sema::Ty, conserved: &[String]) -> Option<String> {
    use patina_sema::Ty;
    match ty {
        Ty::Conserved(a) => Some(conserved.get(a as usize)?.to_lowercase()),
        Ty::Map(kv) => holds(kv.1, conserved),
        Ty::Struct(s) => s.fields.iter().find_map(|(_, t)| holds(*t, conserved)),
        Ty::Opt(t) => holds(*t, conserved),
        t if t.is_unique() => Some(t.count_word()),
        _ => None,
    }
}

/// The fields of a var's value that each keep what they hold in a cell of their
/// own, as the lowering names the cells (`sales/7/price`): a map's value's fields
/// that hold coins or a stack, by the field of the value they are in, when there
/// are more than one. Empty when there is one, kept in the entry's cell.
fn cells_of(ty: patina_sema::Ty) -> Vec<String> {
    use patina_sema::Ty;
    fn parts(t: Ty, field: Option<&str>, out: &mut Vec<String>) {
        match t {
            Ty::Struct(s) => {
                for (name, ft) in &s.fields {
                    parts(*ft, Some(field.unwrap_or(name)), out);
                }
            }
            t if t.is_unique() => out.push(field.unwrap_or(".").to_string()),
            _ => {}
        }
    }
    let value = match ty {
        Ty::Map(kv) => kv.1,
        t => t,
    };
    let mut out = Vec::new();
    parts(value, None, &mut out);
    if out.len() < 2 {
        out.clear();
    }
    out
}

/// The cells of `var` that `was` names and `now` doesn't ([`FieldShape::cells`]),
/// as a creator reads them: `sales/<key>/extra`, or `sales/<key>` for the entry's.
fn lost_cells(var: &str, was: &[String], now: &[String]) -> Vec<String> {
    let named = |cells: &[String]| -> Vec<String> {
        match cells {
            [] => vec![format!("{var}/<key>")],
            fields => fields.iter().map(|f| format!("{var}/<key>/{f}")).collect(),
        }
    };
    let now = named(now);
    named(was)
        .into_iter()
        .filter(|c| !now.contains(c))
        .collect()
}

/// A part as the engine is told of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartShape {
    pub fields: Vec<FieldShape>,
    /// Whether it is sent to players' machines; `None` when not known (a shape
    /// read from the ledger).
    pub replicated: Option<bool>,
    /// Its persist version; `None` when the build declares none for it.
    pub version: Option<u16>,
    /// Whether that version is a development draft (D09): saved copies of it are
    /// carried over by name, and no upgrade runs for them.
    pub draft: bool,
}

/// The shape of a mod as the engine sees it at a reload: its parts with their
/// fields, the permissions it uses and its amount types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReloadShape {
    /// Each part, by local id.
    pub parts: BTreeMap<String, PartShape>,
    /// Each unit, by its base part's local id: its name and the file that
    /// declares it. Empty when not known (a shape read from the ledger, which is
    /// every part there ever was, not what a game runs).
    pub units: BTreeMap<String, (String, String)>,
    /// The permissions it uses; `None` when not known (a shape read from the
    /// ledger).
    pub uses: Option<Vec<String>>,
    /// Its amount types; `None` when not known.
    pub conserved: Option<Vec<String>>,
    /// What its units offer to other mods: each unit (by its base
    /// part's local id) and trait, as `conveyor:Freezable`. Empty when nothing is
    /// offered, and when it is not known (a shape read from the ledger, or from a
    /// component built before this compiler wrote the line): either way there is
    /// nothing a later save could be said to take away.
    pub offers: Vec<String>,
    /// Each handler whose timer the host takes at load, by its name
    /// (`Bloom.every ~grow_time`): how it runs, as the host was told it
    /// ([`patina_sema::kinds::KindData::load_form`]; Manifold's block timers [B4]).
    pub load_forms: BTreeMap<String, String>,
}

impl ReloadShape {
    /// The shape of a build's units. `saved_parts` is each unit's saved
    /// parts, by its index ([`patina_backend::HostBackend::saved_parts`]; none for a
    /// holder that isn't a unit, or past the list's end), `kinds` each part's declared kinds, by
    /// local id, `replicated` the parts declared as sent to players' machines,
    /// `versions` each part's persist version and `drafts` the parts whose version
    /// is a draft: all as the build declares them.
    #[allow(clippy::too_many_arguments)]
    pub fn of(
        units: &[UnitSig],
        saved_parts: &[Vec<SavedPart>],
        names: &dyn Names,
        uses: &[String],
        conserved: &[String],
        kinds: &BTreeMap<String, Vec<String>>,
        replicated: &[String],
        offers: &[String],
        versions: &BTreeMap<String, u16>,
        drafts: &[String],
    ) -> Self {
        let mut out = ReloadShape {
            uses: Some(uses.to_vec()),
            conserved: Some(conserved.to_vec()),
            offers: offers.to_vec(),
            ..Default::default()
        };
        for (ci, c) in units.iter().enumerate() {
            let saved = saved_parts.get(ci).map_or(&[][..], Vec::as_slice);
            if c.is_attached() {
                out.units
                    .insert(snake(&c.name), (c.name.clone(), c.file.clone()));
            }
            for h in &c.handlers {
                if let Some(form) = h.ext.load_form(&c.settings) {
                    out.load_forms.insert(h.qualified.clone(), form);
                }
            }
            for p in saved {
                // A dependency's settings part is its mod's alone [ladder-on-base C2].
                if c.foreign.is_some() && p.settings {
                    continue;
                }
                let declared = kinds.get(&p.local_id);
                let fields = p
                    .members
                    .iter()
                    .enumerate()
                    .map(|(k, &i)| {
                        let (n, t) = p.member(c, i);
                        FieldShape {
                            name: n.to_string(),
                            ty: shape_ty(t, names),
                            kind: declared.and_then(|d| d.get(k)).cloned(),
                            holds: (!p.settings).then(|| holds(t, conserved)).flatten(),
                            cells: (!p.settings && holds(t, conserved).is_some())
                                .then(|| cells_of(t)),
                        }
                    })
                    .collect();
                out.parts.insert(
                    p.local_id.clone(),
                    PartShape {
                        fields,
                        replicated: Some(replicated.contains(&p.local_id)),
                        version: versions.get(&p.local_id).copied(),
                        draft: drafts.contains(&p.local_id),
                    },
                );
            }
        }
        out
    }

    /// The newest shape the ledger has of each part it ever recorded (parts only),
    /// each a release: the fallback when nothing better says what the game runs.
    pub fn from_ledger(ledger: &ShapeLedger) -> Self {
        let mut out = ReloadShape::default();
        for part in ledger.parts() {
            // A row that is no part's [Q36].
            if ledger::is_mark(&part) {
                continue;
            }
            let Some(row) = ledger.newest(&part) else {
                continue;
            };
            let kinds: Vec<&str> = match row.kinds.as_str() {
                ledger::NO_KINDS => Vec::new(),
                k => k.split(';').collect(),
            };
            let fields = row
                .shape
                .split(',')
                .filter(|f| !f.is_empty())
                .filter_map(|f| f.split_once(':'))
                .enumerate()
                .map(|(k, (n, t))| FieldShape {
                    name: n.to_string(),
                    ty: t.to_string(),
                    kind: kinds.get(k).map(|k| k.to_string()),
                    holds: None,
                    cells: None,
                })
                .collect();
            out.parts.insert(
                part,
                PartShape {
                    fields,
                    replicated: None,
                    version: Some(row.version),
                    draft: false,
                },
            );
        }
        out
    }

    /// Whether it says nothing of what a game runs: no part, and no timer taken at
    /// load.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.load_forms.is_empty()
    }

    /// The shape as the text a component carries ([`SECTION`]): a header line, then
    /// a line each for the permissions (`uses`), the conserved types (`conserved`),
    /// what is offered (`offers`), every unit (`unit <base part> <Name> <file>`),
    /// every handler the host takes at load (`load_form <form> <name>`), and every
    /// part (`part <local id> <replicated|authority|?> <version|?>`, then `draft`
    /// when it is one) followed by its fields (`field <name> <type> <kind|?>`, then
    /// what it holds when it holds a conserved or unique value). Names, types and
    /// kinds hold no spaces; a file and a handler's name may.
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        if let Some(uses) = &self.uses {
            let _ = writeln!(out, "uses {}", uses.join(" "));
        }
        if let Some(conserved) = &self.conserved {
            let _ = writeln!(out, "conserved {}", conserved.join(" "));
        }
        // Written only when something is offered: a unit that offers nothing
        // carries the shape it always did.
        if !self.offers.is_empty() {
            let _ = writeln!(out, "offers {}", self.offers.join(" "));
        }
        for (base, (name, file)) in &self.units {
            let _ = writeln!(out, "unit {base} {name} {file}");
        }
        // A handler's name may hold spaces: it comes last.
        for (name, form) in &self.load_forms {
            let _ = writeln!(out, "load_form {form} {name}");
        }
        for (id, part) in &self.parts {
            let sent = match part.replicated {
                Some(true) => "replicated",
                Some(false) => "authority",
                None => "?",
            };
            let version = part.version.map_or("?".to_string(), |v| v.to_string());
            let draft = if part.draft { " draft" } else { "" };
            let _ = writeln!(out, "part {id} {sent} {version}{draft}");
            for f in &part.fields {
                let kind = f.kind.as_deref().unwrap_or("?");
                match &f.holds {
                    Some(h) => match f.cells.as_deref() {
                        Some(cells) if !cells.is_empty() => {
                            let cells = cells.join(",");
                            let _ = writeln!(out, "field {} {} {kind} {h} @{cells}", f.name, f.ty);
                        }
                        _ => {
                            let _ = writeln!(out, "field {} {} {kind} {h}", f.name, f.ty);
                        }
                    },
                    None => {
                        let _ = writeln!(out, "field {} {} {kind}", f.name, f.ty);
                    }
                }
            }
        }
        out
    }

    /// Read [`ReloadShape::to_text`]'s text; `None` when it is not that (another
    /// version of the format, or damaged).
    pub fn from_text(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != HEADER {
            return None;
        }
        let mut out = ReloadShape::default();
        let mut part: Option<String> = None;
        let words = |rest: &str| -> Vec<String> {
            rest.split(' ')
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect()
        };
        for line in lines {
            let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
            match what {
                "uses" => out.uses = Some(words(rest)),
                "conserved" => out.conserved = Some(words(rest)),
                "offers" => out.offers = words(rest),
                "load_form" => {
                    let (form, name) = rest.split_once(' ')?;
                    out.load_forms.insert(name.to_string(), form.to_string());
                }
                "unit" => {
                    let mut it = rest.splitn(3, ' ');
                    let (base, name) = (it.next()?, it.next()?);
                    out.units.insert(
                        base.to_string(),
                        (name.to_string(), it.next().unwrap_or("").to_string()),
                    );
                }
                "part" => {
                    let mut it = rest.split(' ');
                    let (id, sent) = (it.next()?, it.next()?);
                    let version = match it.next()? {
                        "?" => None,
                        v => Some(v.parse().ok()?),
                    };
                    let draft = match it.next() {
                        None => false,
                        Some("draft") => true,
                        Some(_) => return None,
                    };
                    if it.next().is_some() {
                        return None;
                    }
                    let replicated = match sent {
                        "replicated" => Some(true),
                        "authority" => Some(false),
                        "?" => None,
                        _ => return None,
                    };
                    out.parts.insert(
                        id.to_string(),
                        PartShape {
                            fields: Vec::new(),
                            replicated,
                            version,
                            draft,
                        },
                    );
                    part = Some(id.to_string());
                }
                "field" => {
                    let mut it = rest.splitn(4, ' ');
                    let (name, ty, kind) = (it.next()?, it.next()?, it.next()?);
                    // What it holds, then its cells of their own when it has some.
                    let (holds, cells) = match it.next() {
                        None => (None, None),
                        Some(rest) => match rest.split_once(" @") {
                            Some((h, cells)) => (
                                Some(h.to_string()),
                                Some(cells.split(',').map(str::to_string).collect()),
                            ),
                            None => (Some(rest.to_string()), Some(Vec::new())),
                        },
                    };
                    out.parts.get_mut(part.as_ref()?)?.fields.push(FieldShape {
                        name: name.to_string(),
                        ty: ty.to_string(),
                        kind: (kind != "?").then(|| kind.to_string()),
                        holds,
                        cells,
                    });
                }
                _ => return None,
            }
        }
        Some(out)
    }

    /// The shape a component carries, if it carries one: what the engine runs when
    /// it loads that component.
    pub fn from_component(component: &[u8]) -> Option<Self> {
        let data = patina_wasm::sections::custom_section(component, SECTION)?;
        ReloadShape::from_text(std::str::from_utf8(&data).ok()?)
    }

    /// `component` with this shape in its [`SECTION`].
    pub fn into_component(&self, component: Vec<u8>) -> Vec<u8> {
        patina_wasm::sections::with_custom_section(component, SECTION, self.to_text().as_bytes())
    }
}

/// How the engine carries a saved value of one kind over to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// As it is.
    Same,
    /// Converted without loss (an int to a float, a value to an optional one).
    Widen,
}

/// The host's words for the saved kinds the conversions name beside the core's own
/// (the profile's `saved_kinds`, [`SavedKindRole`]): Manifold's `EntityRef` and
/// `AssetRef`. A role the host fills with no word is one its saved state never holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostKinds<'a> {
    /// The kind of a carrier's handle a var keeps ([`SavedKindRole::Handle`]).
    pub handle: Option<&'a str>,
    /// The kind of an asset reference, written `<word>(<registry>)`
    /// ([`SavedKindRole::Asset`]).
    pub asset: Option<&'a str>,
}

impl<'a> HostKinds<'a> {
    /// The words `surface` gives the roles.
    pub fn of(surface: &'a patina_sema::surface::SurfaceProfile) -> Self {
        HostKinds {
            handle: surface.saved_kind_for(SavedKindRole::Handle),
            asset: surface.saved_kind_for(SavedKindRole::Asset),
        }
    }
}

/// Whether and how a value of declared kind `old` converts to kind `new`, by the
/// host's runtime's rule (Manifold's engine's `persist_migrate.rs`, `conversion`), on
/// kinds as the ledger spells them: the same kind, any integer to `F64`, `T` to an
/// option of what `T` converts to, options element by element; records and enums
/// always convert (field by field, case by name); a host's handle kind to itself, and
/// its asset kind to itself of the same registry (`host`); anything else does not,
/// and the host starts the var again.
pub fn conversion(old: &str, new: &str, host: HostKinds<'_>) -> Option<Conversion> {
    let int = |k: &str| matches!(k, "I64" | "U64");
    let inner = |k: &str, of: &str| -> Option<String> {
        k.strip_prefix(of)
            .and_then(|r| r.strip_prefix('('))
            .and_then(|r| r.strip_suffix(')'))
            .map(str::to_string)
    };
    if int(old) && int(new) {
        return (old == new).then_some(Conversion::Same);
    }
    if int(old) && new == "F64" {
        return Some(Conversion::Widen);
    }
    // (A handle in a var is the same value in every build.)
    let plain = |k: &str| matches!(k, "F64" | "Bool" | "String") || host.handle == Some(k);
    if plain(old) && old == new {
        return Some(Conversion::Same);
    }
    if let Some(asset) = host.asset
        && let (Some(a), Some(b)) = (inner(old, asset), inner(new, asset))
    {
        return (a == b).then_some(Conversion::Same);
    }
    if let (Some(a), Some(b)) = (inner(old, "Option"), inner(new, "Option")) {
        return conversion(&a, &b, host);
    }
    // A list, a map's stored form among them, element by element [A5].
    if let (Some(a), Some(b)) = (inner(old, "List"), inner(new, "List")) {
        return conversion(&a, &b, host);
    }
    let is = |k: &str, of: &str| inner(k, of).is_some();
    if (is(old, "Record") && is(new, "Record")) || (is(old, "Enum") && is(new, "Enum")) {
        return Some(Conversion::Same);
    }
    if let Some(b) = inner(new, "Option") {
        return conversion(old, &b, host).map(|_| Conversion::Widen);
    }
    None
}

/// What becomes of a var's saved value when its type or kind changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carried {
    /// Nothing to say: unchanged, widened, or converted by names.
    Fine,
    /// The kind is the same and the type is not (`time` to `float`): the saved
    /// value stays as it is, whatever the new type means by it.
    Kept,
    /// No conversion: the engine starts it again.
    Reset,
}

fn carried(old: &FieldShape, ty: &str, kind: Option<&str>, host: HostKinds<'_>) -> Carried {
    let (Some(old_kind), Some(kind)) = (old.kind.as_deref(), kind) else {
        // Kinds not known on one side: by the types' names, as before kinds were
        // recorded (`int` to `float`, `T` to `T?`).
        let widens = old.ty == ty
            || (old.ty == "int" && ty == "float")
            || ty.strip_suffix('?').is_some_and(|inner| inner == old.ty);
        return if widens {
            Carried::Fine
        } else {
            Carried::Reset
        };
    };
    match conversion(old_kind, kind, host) {
        None => Carried::Reset,
        Some(Conversion::Widen) => Carried::Fine,
        // A plain value read as another type. A record or an enum is carried by
        // its fields' and cases' names, so another type name changes nothing.
        Some(Conversion::Same) if old.ty != ty && !old_kind.contains('(') => Carried::Kept,
        Some(Conversion::Same) => Carried::Fine,
    }
}

/// What the engine's development reload takes live, beyond code: its contract
/// flags, so an edit it takes isn't said to need a restart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Live {
    /// A new unit, or a new part of one (`reload_adds_units`).
    pub adds_units: bool,
    /// A node added to or dropped from `[permissions] uses`
    /// (`reload_reapproves_uses`).
    pub reapproves_uses: bool,
}

impl Live {
    /// The engine's flag for [`Live::adds_units`].
    pub const ADDS_UNITS: &str = "reload_adds_units";
    /// The engine's flag for [`Live::reapproves_uses`].
    pub const REAPPROVES_USES: &str = "reload_reapproves_uses";

    /// What an engine with these contract flags takes live.
    pub fn of(features: &BTreeMap<String, bool>) -> Self {
        let has = |f: &str| features.get(f) == Some(&true);
        Live {
            adds_units: has(Self::ADDS_UNITS),
            reapproves_uses: has(Self::REAPPROVES_USES),
        }
    }
}

/// What [`check`] says of a build, and whether the engine refuses the reload
/// whole.
#[derive(Debug, Default)]
pub struct Said {
    pub diagnostics: Vec<Diagnostic>,
    /// An edit the engine rejects the whole reload for (a change of who a part is
    /// sent to; before [`Live`]'s flags, a new unit or part, or of the mod's
    /// permissions): the game keeps the code it runs, so the next save is compared
    /// with that.
    pub refused: bool,
}

/// Compare a build with the shape the game runs: one diagnostic per edit that needs
/// a restart or loses saved values. `saved_parts` is each unit's saved parts,
/// by its index, as [`ReloadShape::of`] takes them. `upgraded` is, for each unit by name, the
/// vars its `upgrade` sets: such a var's value is the upgrade's business. `live` is
/// what the engine's reload takes beyond code, and `prelude`
/// the host's words, which name a timer's unit in what is said.
///
/// `P0970` comes in two kinds: an edit the engine refuses the whole reload for
/// ([`Said::refused`]), and one whose code it takes while one piece waits for a
/// start (a block's timer, a new amount type).
#[allow(clippy::too_many_arguments)]
pub fn check(
    before: &ReloadShape,
    after: &ReloadShape,
    units: &[UnitSig],
    saved_parts: &[Vec<SavedPart>],
    names: &dyn Names,
    conserved_ranges: &[(String, patina_syntax::TextRange, String)],
    upgraded: &BTreeMap<String, BTreeSet<String>>,
    live: Live,
    prelude: &patina_sema::HostPrelude,
) -> Said {
    let mut out = Vec::new();
    if before.is_empty() {
        return Said::default();
    }
    let refused = std::cell::Cell::new(false);
    // The host's words for what the messages name.
    let words = prelude.words();
    let host = words.noun("host");
    let holder = words.noun("holder");
    let holders = words.noun("holders");
    let held = words.noun("held");
    // The engine takes the code; this piece waits for a start.
    let restart = |range, what: String| {
        Diagnostic::warning("P0970", range, format!("this edit needs a restart: {what}"))
            .help("the running game keeps the code it has until it restarts; the edit is saved and applies then")
    };
    // The engine refuses the whole reload, and runs the code it has.
    let refuses = |range, what: String| {
        refused.set(true);
        restart(range, what)
    };
    // A timer the host takes when the mod loads (Manifold's block timers) runs as
    // it was told it until a restart (E10): a changed one runs as it did and one
    // taken away goes on running [B4].
    for (name, form) in &before.load_forms {
        let owner = name.split('.').next().unwrap_or_default();
        let holder = units
            .iter()
            .find(|c| c.is(KindClass::PerHandle) && c.name == owner);
        // What its unit is, as messages name it: `a block`.
        let a_unit = patina_sema::surface::a(match holder {
            Some(c) => c.noun(prelude),
            None => prelude
                .words()
                .first_of(KindClass::PerHandle)
                .and_then(|k| k.word(&prelude.surface))
                .unwrap_or("unit"),
        });
        match after.load_forms.get(name) {
            Some(now) if now != form => {
                let at = holder.and_then(|c| {
                    c.handlers
                        .iter()
                        .find(|h| h.qualified == *name)
                        .map(|h| (h.event_range, c.file.as_str()))
                });
                if let Some((range, file)) = at {
                    out.push(
                        restart(
                            range,
                            format!(
                                "`{name}` runs as it did: the {host} takes {a_unit}'s timers when the mod loads"
                            ),
                        )
                        .in_file(file),
                    );
                }
            }
            None => {
                let d = restart(
                    holder.map_or(Default::default(), |c| c.name_range),
                    format!(
                        "`{name}` goes on running: the {host} takes {a_unit}'s timers when the mod loads, and keeps them"
                    ),
                );
                out.push(match holder {
                    Some(c) => d.in_file(&c.file),
                    None => d,
                });
            }
            Some(_) => {}
        }
    }
    for (ci, c) in units.iter().enumerate() {
        if !c.is_attached() {
            continue;
        }
        let saved = saved_parts.get(ci).map_or(&[][..], Vec::as_slice);
        let base = snake(&c.name);
        let known = before.parts.contains_key(&base);
        let file = c.file.as_str();
        if !known {
            if live.adds_units {
                continue;
            }
            out.push(
                refuses(
                    c.name_range,
                    format!(
                        "`{}` is a new {holder}, and the {host} adds {holders} only at a start",
                        c.name
                    ),
                )
                .in_file(file),
            );
            continue;
        }
        // Where each var was before: its part and itself.
        let mut was_at: BTreeMap<&str, (&str, &FieldShape)> = BTreeMap::new();
        for (part, shape) in &before.parts {
            if !belongs_to(part, &base) {
                continue;
            }
            for f in &shape.fields {
                was_at.insert(f.name.as_str(), (part.as_str(), f));
            }
        }
        for p in saved {
            let Some(old) = before.parts.get(&p.local_id) else {
                // A part the running code doesn't have: its first member makes it.
                if live.adds_units {
                    continue;
                }
                let Some(&first) = p.members.first() else {
                    continue;
                };
                let (name, range) = if p.settings {
                    (c.settings[first].name.clone(), c.settings[first].name_range)
                } else {
                    (c.vars[first].name.clone(), c.vars[first].name_range)
                };
                let what = if p.settings {
                    format!("`{name}` is `{}`'s first setting", c.name)
                } else {
                    format!("`{name}` is `{}`'s first var for this audience", c.name)
                };
                out.push(
                    refuses(
                        range,
                        format!(
                            "{what}, which adds a part (`{}`) to the {holder}",
                            p.local_id
                        ),
                    )
                    .in_file(file),
                );
                continue;
            };
            // Who the part is sent to: only a settings part's can change, when
            // predicted code starts or stops reaching the unit.
            let now = after.parts.get(&p.local_id).and_then(|s| s.replicated);
            if let (Some(was), Some(now)) = (old.replicated, now)
                && was != now
            {
                let machines = words.noun("local machines");
                let rollback = words.modifier_word(ModifierClass::Rollback, "rollback");
                let what = match (p.settings, now) {
                    (true, true) => format!(
                        "`{}`'s settings start being sent to {machines} ({rollback} code reads them now)",
                        c.name
                    ),
                    (true, false) => format!(
                        "`{}`'s settings stop being sent to {machines} (no {rollback} code reads them any more)",
                        c.name
                    ),
                    (false, true) => {
                        format!("`{}` starts being sent to {machines}", p.local_id)
                    }
                    (false, false) => {
                        format!("`{}` stops being sent to {machines}", p.local_id)
                    }
                };
                out.push(
                    refuses(
                        c.name_range,
                        format!(
                            "{what}, and the {host} changes who a part is sent to only at a start"
                        ),
                    )
                    .in_file(file),
                );
            }
        }
        let sets = |var: &str| upgraded.get(&c.name).is_some_and(|set| set.contains(var));
        let mut kept: BTreeSet<&str> = BTreeSet::new();
        for p in saved.iter().filter(|p| !p.settings) {
            let declared = after.parts.get(&p.local_id);
            // An upgrade runs for a copy saved at a released version older than this
            // build's (D09). A draft's copies are carried over by name: between two
            // saves at one draft, what the upgrade sets is carried as any var is.
            let upgrade_runs = match before.parts.get(&p.local_id) {
                Some(was) => match (was.version, declared.and_then(|d| d.version)) {
                    (Some(old), Some(new)) => !was.draft && new > old,
                    _ => true,
                },
                None => true,
            };
            for (k, &i) in p.members.iter().enumerate() {
                let v = &c.vars[i];
                let ty = shape_ty(v.ty, names);
                let kind = declared
                    .and_then(|d| d.fields.get(k))
                    .and_then(|f| f.kind.as_deref());
                let from = std::iter::once(v.name.as_str())
                    .chain(v.was.iter().map(String::as_str))
                    .find_map(|n| was_at.get(n).map(|at| (n, *at)));
                let Some((old_name, (old_part, old))) = from else {
                    continue;
                };
                kept.insert(old_name);
                // A var that holds items or coins keeps them in cells named after
                // it, which follow it through a `was` rename (E9). Started again
                // empty, it would leave them in cells no entry names (Q10).
                let restarts_held = |why: String| {
                    let what = old.holds.as_ref()?;
                    Some(
                        Diagnostic::error(
                            "P0975",
                            v.name_range,
                            format!(
                                "`{}` holds {what}: {why}, which would lose them.",
                                v.name
                            ),
                        )
                        .help(format!(
                            "keep `{}` as it was, empty it in one release, and change it in the next",
                            v.name
                        ))
                        .in_file(file),
                    )
                };
                // An upgrade that sets it and doesn't run: the copies are a draft's.
                let upgrade_help = if sets(&v.name) {
                    format!(
                        "publish first: `upgrade` runs only for copies a release saved, and these were saved by a development draft, which the {host} carries over by name"
                    )
                } else {
                    format!(
                        "add `upgrade(old) {{ if let before = old.{old_name} {{ {} = … }} }}`",
                        v.name
                    )
                };
                if old_part != p.local_id {
                    if let Some(d) = restarts_held(
                        "moving it to another audience starts every copy of it again empty".into(),
                    ) {
                        out.push(d);
                        continue;
                    }
                    // The engine upgrades a part the save had, reading every part it
                    // saved (its E1): an upgrade that sets the var carries it over
                    // [O5; versioning-2]. A part new to the save has no copy to upgrade.
                    let part_was_saved = before.parts.contains_key(&p.local_id);
                    if sets(&v.name) && upgrade_runs && part_was_saved {
                        continue;
                    }
                    let help = if !part_was_saved {
                        "each audience is saved apart (O5): a var that changes who sees it is a new var, and its new part is new to the save, so no copy of it is upgraded".to_string()
                    } else if sets(&v.name) {
                        upgrade_help.clone()
                    } else {
                        format!(
                            "each audience is saved apart (O5); to carry it over, add `upgrade(old) {{ if let before = old.{old_name} {{ {} = before }} }}`",
                            v.name
                        )
                    };
                    out.push(
                        Diagnostic::warning(
                            "P0971",
                            v.name_range,
                            format!(
                                "`{}` moves to another audience, so every copy starts it again at its starting value",
                                v.name
                            ),
                        )
                        .help(help)
                        .in_file(file),
                    );
                    continue;
                }
                // Changed so that it no longer holds what its cells hold.
                let now_holds = declared
                    .and_then(|d| d.fields.get(k))
                    .and_then(|f| f.holds.as_deref());
                if old.holds.is_some()
                    && now_holds != old.holds.as_deref()
                    && let Some(d) =
                        restarts_held(format!("as {} it can't keep them", article(&ty)))
                {
                    out.push(d);
                    continue;
                }
                // Changed so that its items are kept in other cells: a field that
                // holds one taken out of the value's struct, or a struct with one
                // given a second (its first leaves the entry's cell), which leaves
                // what the old cells hold where no entry names it (final list D11).
                let now_cells = declared
                    .and_then(|d| d.fields.get(k))
                    .and_then(|f| f.cells.as_deref());
                if let (Some(_), Some(was), Some(now)) =
                    (old.holds.as_ref(), old.cells.as_deref(), now_cells)
                {
                    let lost = lost_cells(&v.name, was, now);
                    if !lost.is_empty() {
                        let lost = lost
                            .iter()
                            .map(|c| format!("`{c}`"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        out.push(
                            Diagnostic::error(
                                "P0975",
                                v.name_range,
                                format!(
                                    "`{}` keeps {held} in {lost}, which this save no longer names: that would lose them.",
                                    v.name
                                ),
                            )
                            .help(format!(
                                "keep which fields of `{}`'s value hold {held} as they are, empty it in one release, and change them in the next",
                                v.name
                            ))
                            .in_file(file),
                        );
                        continue;
                    }
                }
                // What an upgrade sets is the upgrade's to carry, when it runs.
                if sets(&v.name) && upgrade_runs {
                    continue;
                }
                match carried(old, &ty, kind, HostKinds::of(&prelude.surface)) {
                    Carried::Fine => {}
                    Carried::Reset if old.holds.is_some() => out.extend(restarts_held(format!(
                        "as {} every copy of it starts again empty",
                        article(&ty)
                    ))),
                    Carried::Reset => out.push(
                        Diagnostic::warning(
                            "P0971",
                            v.name_range,
                            format!(
                                "`{}` was {} and is now {}: every copy starts it again at its starting value",
                                v.name,
                                article(&old.ty),
                                article(&ty)
                            ),
                        )
                        .help(format!("to carry the value over, {upgrade_help}"))
                        .in_file(file),
                    ),
                    Carried::Kept => out.push(
                        Diagnostic::warning(
                            "P0971",
                            v.name_range,
                            format!(
                                "`{}` was {} and is now {}: every copy keeps its {}",
                                v.name,
                                article(&old.ty),
                                article(&ty),
                                match kind {
                                    Some("String") => "text",
                                    Some("Bool") => "value",
                                    _ => "number",
                                }
                            ),
                        )
                        .help(format!(
                            "the saved value is read as it is, as {}; to change it, {upgrade_help}",
                            article(&ty)
                        ))
                        .in_file(file),
                    ),
                }
            }
        }
        // A var that holds items or coins can't be removed: they would vanish
        // (Q10, A6).
        for (n, (_, f)) in was_at.iter().filter(|(n, _)| !kept.contains(*n)) {
            if let Some(what) = &f.holds {
                out.push(holds_removed(c.name_range, n, what, &words).in_file(file));
            }
        }
        let dropped: Vec<&str> = was_at
            .iter()
            .filter(|(n, (part, _))| !kept.contains(*n) && !part.ends_with("--settings"))
            .filter(|(_, (_, f))| f.holds.is_none())
            // A timer's own var is no creator's: a timer taken out, or one whose
            // interval was rewritten, takes its var with it and nothing is lost.
            .filter(|(n, _)| !n.starts_with(patina_sema::TIMER_VAR))
            .map(|(n, _)| *n)
            .collect();
        if !dropped.is_empty() {
            out.push(
                Diagnostic::warning(
                    "P0972",
                    c.name_range,
                    format!(
                        "every copy of `{}` loses {}: no var has {} any more",
                        c.name,
                        dropped
                            .iter()
                            .map(|n| format!("`{n}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                        if dropped.len() == 1 {
                            "its name"
                        } else {
                            "their names"
                        }
                    ),
                )
                .help("if a var was renamed, name its old name: `var load = 0.0 was items_on_belt`")
                .in_file(file),
            );
        }
    }
    // A unit the game runs that no script declares any more. The engine applies
    // that live: it takes the unit off every entity. A script seen half saved
    // looks the same, so say it before the package is written.
    for (base, (name, file)) in &before.units {
        if after.units.contains_key(base) {
            continue;
        }
        // One whose vars hold items or coins can't go: they would vanish (Q10).
        let holding: Vec<(&str, &str)> = before
            .parts
            .iter()
            .filter(|(part, _)| *part == base || part.starts_with(&format!("{base}--")))
            .flat_map(|(_, shape)| shape.fields.iter())
            .filter_map(|f| Some((f.name.as_str(), f.holds.as_deref()?)))
            .collect();
        if let Some((var, what)) = holding.first() {
            out.push(
                Diagnostic::error(
                    "P0975",
                    patina_syntax::TextRange::default(),
                    format!(
                        "this save removes the {holder} `{name}`, whose `{var}` holds {what}: removing it would lose them. Empty it in one release, remove it in the next."
                    ),
                )
                .in_file(file),
            );
            continue;
        }
        let vars: Vec<String> = before
            .parts
            .iter()
            .filter(|(part, _)| {
                (*part == base || part.starts_with(&format!("{base}--")))
                    && !part.ends_with("--settings")
            })
            .flat_map(|(_, shape)| shape.fields.iter())
            .filter(|f| !f.name.starts_with(patina_sema::TIMER_VAR))
            .map(|f| format!("`{}`", f.name))
            .collect();
        let with = match vars.is_empty() {
            true => String::new(),
            false => format!(", and its {} with it", vars.join(", ")),
        };
        out.push(
            Diagnostic::warning(
                "P0972",
                patina_syntax::TextRange::default(),
                format!(
                    "this save removes the {holder} `{name}`: every {} that has one loses it{with}",
                    words.noun("carrier")
                ),
            )
            .help(match live.adds_units {
                true => format!("if its script is only being saved or moved, save again: {} that comes back starts at its starting values", patina_sema::surface::a(holder)),
                false => format!("if its script is only being saved or moved, save again before the game reloads; {} that comes back later needs a restart", patina_sema::surface::a(holder)),
            })
            .in_file(file),
        );
    }
    if let (Some(a), Some(b)) = (&before.uses, &after.uses)
        && a != b
        && !live.reapproves_uses
        && let Some(c) = units.first()
    {
        out.push(
            refuses(
                c.name_range,
                "the mod's permissions (`[permissions] uses` in mod.toml) changed".to_string(),
            )
            .in_file(&c.file),
        );
    }
    // A unit that offered a trait to other mods and no longer does: their
    // queries stop finding it at the reload [X3]. (A unit that is gone
    // altogether is said above.)
    for gone in before.offers.iter().filter(|o| !after.offers.contains(o)) {
        let Some((base, tr)) = gone.split_once(':') else {
            continue;
        };
        let Some(c) = units
            .iter()
            .find(|c| c.is_attached() && snake(&c.name) == base)
        else {
            continue;
        };
        out.push(
            Diagnostic::warning(
                "P0974",
                c.name_range,
                format!(
                    "`{}` no longer offers `{tr}`: other mods will stop finding it.",
                    c.name
                ),
            )
            .help(format!("a mod that asks for what offers the trait finds this {holder} no more, from the reload on; offer it again and it is found again"))
            .in_file(&c.file),
        );
    }
    if let (Some(a), Some(b)) = (&before.conserved, &after.conserved) {
        let conserved_word = words
            .first_of(KindClass::Conserved)
            .and_then(|k| k.word(&prelude.surface))
            .unwrap_or("conserved");
        for (name, range, file) in conserved_ranges {
            if b.contains(name) && !a.contains(name) {
                out.push(
                    restart(
                        *range,
                        format!(
                            "`{name}` is a new {conserved_word} type, whose kind the {host} reads at a start"
                        ),
                    )
                    .in_file(file),
                );
            }
        }
    }
    Said {
        diagnostics: out,
        refused: refused.get(),
    }
}

/// Q10's words for a var that holds conserved or unique values and is gone, in the
/// host's `words`.
fn holds_removed(
    range: patina_syntax::TextRange,
    var: &str,
    what: &str,
    words: &patina_sema::surface::Words<'_>,
) -> Diagnostic {
    Diagnostic::error(
        "P0975",
        range,
        format!(
            "`{var}` holds {what}: removing it would lose them. Empty it in one release, remove it in the next."
        ),
    )
    .help(format!(
        "a var that holds {} hands them on before it goes: {}",
        words.noun("held"),
        words.noun("held help")
    ))
}

fn article(ty: &str) -> String {
    let vowel = ty.chars().next().is_some_and(|c| "aeiouAEIOU".contains(c));
    format!("{} {ty}", if vowel { "an" } else { "a" })
}

#[cfg(test)]
#[path = "../tests/src/reload_test.rs"]
mod tests;
