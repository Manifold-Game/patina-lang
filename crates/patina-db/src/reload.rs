//! What a save does to a running game (decisions O5; the engine's live state
//! migration, as built). Each build is compared with the code the game runs, and an
//! edit the engine can't apply live, or one that loses saved values, is reported at
//! its line before the package is written, so `patina watch` (and later the studio,
//! before the save) says it first:
//!
//! | The edit | The engine | Here |
//! |---|---|---|
//! | a new component, or a component's first synced var or first setting (a new part) | refuses: "a component was added", needs a restart | warning `P0970` at the component or member |
//! | a part that starts or stops being sent to players' machines (predicted code reaches a component's settings, or no longer does) | refuses: its replication changed, needs a restart | warning `P0970` at the component |
//! | a mod permission added or removed | refuses: needs a restart | warning `P0970` at the component |
//! | a new amount type | its data file loads at the next start | warning `P0970` at the amount |
//! | a var moved to another audience (`var` to `sync var`) | resets it on every copy | warning `P0971` at the var |
//! | a var's kind changed to one its values don't convert to, and no `upgrade` sets it | resets it on every copy | warning `P0971` at the var |
//! | a var's type changed and its kind did not (`time` to `float`), and no `upgrade` sets it | keeps the saved value as it is | warning `P0971` at the var |
//! | a var removed (no `was` names it) | drops its value from every copy | warning `P0972` at the component |
//! | a component removed (its script emptied, deleted or renamed away) | takes it off every entity, its values with it | warning `P0972` at the file it was in |
//! | a var that holds items or coins removed, or its component removed | sends them to lost-and-found (E9) | error `P0975` (Q10): they can't leave the mod's hands [A6] |
//! | a var that holds items or coins moved to another audience, or changed so it starts again | leaves them in cells no entry names | error `P0975` (Q10) |
//! | a map whose value's struct changes which fields hold coins or stacks, so its items are kept in other cells (a holding field taken out, a second given to a struct with one) | leaves what the old cells hold where no entry names it | error `P0975` (D11) |
//! | a var that holds items or coins renamed with `was` | moves its cells with it (E9) | applies live |
//! | a block's timer whose interval changed, or one taken away | keeps the timer it took at load (E10) | warning `P0970` at the timer or the block |
//!
//! Everything else applies live: new vars start at their starting value, `was`
//! names carry values over, safe widenings convert, an `upgrade` runs on each copy.
//!
//! **What the game runs** is a [`ReloadShape`]: the shape of the last build that
//! reached it. `patina watch` keeps it in memory. Every component the compiler
//! builds carries its own in a custom section ([`SECTION`]), so `patina build` reads
//! it from the component on the disk before it writes the next one: it is by
//! construction the shape of the code the engine loads from that folder. The shape
//! ledger is the fallback for a component built before the section existed; it is
//! every part the mod ever had, so it can't say what was removed.
//!
//! **Kinds, not names.** Whether a changed var keeps its value is decided on the
//! declared field kinds with the engine's own rule ([`conversion`] mirrors
//! `manifold-engine/src/persist_migrate.rs`), not on type names.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use patina_manifold::decls::{parts, snake};
use patina_manifold::package::{self, ShapeLedger};
use patina_sema::items::SettingSig;
use patina_sema::{ComponentSig, Diagnostic, Names};

/// The custom section a component carries its [`ReloadShape`] in.
pub const SECTION: &str = "patina:reload-shape";

/// The first line of the section's text; the number is the format's version. Format
/// 2 gives each part its persist version and whether it is a draft (D09); format 1,
/// still read, gives neither.
const HEADER: &str = "patina-reload-shape 2";
const HEADER_1: &str = "patina-reload-shape 1";

/// A field of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldShape {
    pub name: String,
    /// Its type as written: `int`, `time`, `Phase`, `Pair?`.
    pub ty: String,
    /// Its declared kind (`patina_manifold::package::kind_text`); `None` when not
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
fn holds(ty: patina_sema::Ty, amounts: &[String]) -> Option<String> {
    use patina_sema::Ty;
    match ty {
        Ty::Amount(a) => Some(amounts.get(a as usize)?.to_lowercase()),
        Ty::Map(kv) => holds(kv.1, amounts),
        Ty::Struct(s) => s.fields.iter().find_map(|(_, t)| holds(*t, amounts)),
        Ty::Opt(t) => holds(*t, amounts),
        t if t.is_unique() => Some("items".into()),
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
    /// Its persist version; `None` when not known (a component built before format
    /// 2).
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
    /// Each component, by its base part's local id: its name and the file that
    /// declares it. Empty when not known (a shape read from the ledger, which is
    /// every part there ever was, not what a game runs).
    pub components: BTreeMap<String, (String, String)>,
    /// The permissions it uses; `None` when not known (a shape read from the
    /// ledger).
    pub uses: Option<Vec<String>>,
    /// Its amount types; `None` when not known.
    pub amounts: Option<Vec<String>>,
    /// What its components offer to other mods: each component (by its base
    /// part's local id) and trait, as `conveyor:Freezable`. Empty when nothing is
    /// offered, and when it is not known (a shape read from the ledger, or from a
    /// component built before this compiler wrote the line): either way there is
    /// nothing a later save could be said to take away.
    pub offers: Vec<String>,
    /// Each block timer, by its name (`Bloom.every ~grow_time`): how it runs, as
    /// the engine was told it at load [B4].
    pub block_timers: BTreeMap<String, String>,
}

/// How a block's timer runs, as a word with no spaces: `memoryless:480`, in ticks
/// `exact:20t`, following a setting `exact:grow_time*0.5@480`: the setting, the
/// number and the script's default. The definition's value is not in it: the engine
/// follows a data patch or a live edit of the definition, so that is no change of
/// the timer; a new default in the script is said to need a restart, as before
/// [blocks-1b].
fn timer_form(t: patina_sema::items::BlockTimer, settings: &[SettingSig]) -> String {
    use patina_sema::items::{BlockTimer as T, Interval as I};
    let s = |bits: u64| f64::from_bits(bits);
    let i = |x: I| match x {
        I::Secs(b) => format!("{}", s(b)),
        I::Ticks(n) => format!("{n}t"),
        I::Setting {
            setting,
            scale,
            ticks,
            ..
        } => {
            let named = settings.get(usize::from(setting));
            let default = match named.map(|x| &x.init) {
                Some(patina_sema::items::Const::Float(b)) => f64::from_bits(*b),
                Some(patina_sema::items::Const::Int(n)) => *n as f64,
                _ => 0.0,
            };
            format!(
                "{}*{}{}@{default}",
                named.map_or("?", |x| x.name.as_str()),
                s(scale),
                if ticks { "t" } else { "" }
            )
        }
    };
    match t {
        T::Exact(x) => format!("exact:{}", i(x)),
        T::Memoryless(x) => format!("memoryless:{}", i(x)),
        T::Chance { step, chance } => format!("chance:{}:{}", i(step), s(chance)),
        T::Range(lo, hi) => format!("range:{}:{}", i(lo), i(hi)),
    }
}

impl ReloadShape {
    /// The shape of a build's components. `kinds` is each part's declared kinds, by
    /// local id, `replicated` the parts declared as sent to players' machines,
    /// `versions` each part's persist version and `drafts` the parts whose version
    /// is a draft: all as the build declares them.
    #[allow(clippy::too_many_arguments)]
    pub fn of(
        components: &[ComponentSig],
        names: &dyn Names,
        uses: &[String],
        amounts: &[String],
        kinds: &BTreeMap<String, Vec<String>>,
        replicated: &[String],
        offers: &[String],
        versions: &BTreeMap<String, u16>,
        drafts: &[String],
    ) -> Self {
        let mut out = ReloadShape {
            uses: Some(uses.to_vec()),
            amounts: Some(amounts.to_vec()),
            offers: offers.to_vec(),
            ..Default::default()
        };
        for c in components {
            if c.is_component() {
                out.components
                    .insert(snake(&c.name), (c.name.clone(), c.file.clone()));
            }
            for h in &c.handlers {
                if let Some(t) = h.block_timer {
                    out.block_timers
                        .insert(h.qualified.clone(), timer_form(t, &c.settings));
                }
            }
            for p in parts(c) {
                // A dependency's settings part is its mod's alone [ladder-on-base C2].
                if c.foreign.is_some() && p.settings {
                    continue;
                }
                let declared = kinds.get(&p.local_id);
                let fields = p
                    .vars
                    .iter()
                    .enumerate()
                    .map(|(k, &i)| {
                        let (n, t, _) = p.member(c, i);
                        FieldShape {
                            name: n.to_string(),
                            ty: shape_ty(t, names),
                            kind: declared.and_then(|d| d.get(k)).cloned(),
                            holds: (!p.settings).then(|| holds(t, amounts)).flatten(),
                            cells: (!p.settings && holds(t, amounts).is_some())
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
            let Some(row) = ledger.newest(&part) else {
                continue;
            };
            let kinds: Vec<&str> = match &row.kinds {
                Some(k) if k != "-" => k.split(';').collect(),
                _ => Vec::new(),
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

    /// Whether it says nothing of what a game runs: no part, and no block timer.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.block_timers.is_empty()
    }

    /// The shape as the text a component carries ([`SECTION`]): a header line, then
    /// a line each for the permissions (`uses`), the amount types (`amounts`), every
    /// component (`component <base part> <Name> <file>`), and every part (`part
    /// <local id> <replicated|server|?> <version|?>`, then `draft` when it is one)
    /// followed by its fields (`field <name>
    /// <type> <kind|?>`, then what it holds when it holds items or coins). Names,
    /// types and kinds hold no spaces; a file may.
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        if let Some(uses) = &self.uses {
            let _ = writeln!(out, "uses {}", uses.join(" "));
        }
        if let Some(amounts) = &self.amounts {
            let _ = writeln!(out, "amounts {}", amounts.join(" "));
        }
        // Written only when something is offered: a component that offers nothing
        // carries the shape it always did.
        if !self.offers.is_empty() {
            let _ = writeln!(out, "offers {}", self.offers.join(" "));
        }
        for (base, (name, file)) in &self.components {
            let _ = writeln!(out, "component {base} {name} {file}");
        }
        // A block timer's name may hold spaces: it comes last.
        for (name, form) in &self.block_timers {
            let _ = writeln!(out, "timer {form} {name}");
        }
        for (id, part) in &self.parts {
            let sent = match part.replicated {
                Some(true) => "replicated",
                Some(false) => "server",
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
        let format = match lines.next()? {
            HEADER => 2,
            HEADER_1 => 1,
            _ => return None,
        };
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
                "amounts" => out.amounts = Some(words(rest)),
                "offers" => out.offers = words(rest),
                "timer" => {
                    let (form, name) = rest.split_once(' ')?;
                    out.block_timers.insert(name.to_string(), form.to_string());
                }
                "component" => {
                    let mut it = rest.splitn(3, ' ');
                    let (base, name) = (it.next()?, it.next()?);
                    out.components.insert(
                        base.to_string(),
                        (name.to_string(), it.next().unwrap_or("").to_string()),
                    );
                }
                "part" => {
                    let mut it = rest.split(' ');
                    let (id, sent) = (it.next()?, it.next()?);
                    let (version, draft) = match format {
                        1 => (None, false),
                        _ => {
                            let version = match it.next()? {
                                "?" => None,
                                v => Some(v.parse().ok()?),
                            };
                            let draft = match it.next() {
                                None => false,
                                Some("draft") => true,
                                Some(_) => return None,
                            };
                            (version, draft)
                        }
                    };
                    if it.next().is_some() {
                        return None;
                    }
                    let replicated = match sent {
                        "replicated" => Some(true),
                        "server" => Some(false),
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
        let data = package::custom_section(component, SECTION)?;
        ReloadShape::from_text(std::str::from_utf8(&data).ok()?)
    }

    /// `component` with this shape in its [`SECTION`].
    pub fn into_component(&self, component: Vec<u8>) -> Vec<u8> {
        package::with_custom_section(component, SECTION, self.to_text().as_bytes())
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

/// Whether and how a value of declared kind `old` converts to kind `new`, by the
/// engine's rule (`manifold-engine/src/persist_migrate.rs`, `conversion`), on kinds
/// as the ledger spells them: the same kind, any integer to `F64`, `T` to an option
/// of what `T` converts to, options element by element; records and enums always
/// convert (field by field, case by name); anything else does not, and the engine
/// starts the var again.
pub fn conversion(old: &str, new: &str) -> Option<Conversion> {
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
    // (`EntityRef`: an entity in a var, which is the same value in every build.)
    if matches!(old, "F64" | "Bool" | "String" | "EntityRef") && old == new {
        return Some(Conversion::Same);
    }
    if let (Some(a), Some(b)) = (inner(old, "AssetRef"), inner(new, "AssetRef")) {
        return (a == b).then_some(Conversion::Same);
    }
    if let (Some(a), Some(b)) = (inner(old, "Option"), inner(new, "Option")) {
        return conversion(&a, &b);
    }
    // A list, a map's stored form among them, element by element [A5].
    if let (Some(a), Some(b)) = (inner(old, "List"), inner(new, "List")) {
        return conversion(&a, &b);
    }
    let is = |k: &str, of: &str| inner(k, of).is_some();
    if (is(old, "Record") && is(new, "Record")) || (is(old, "Enum") && is(new, "Enum")) {
        return Some(Conversion::Same);
    }
    if let Some(b) = inner(new, "Option") {
        return conversion(old, &b).map(|_| Conversion::Widen);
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

fn carried(old: &FieldShape, ty: &str, kind: Option<&str>) -> Carried {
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
    match conversion(old_kind, kind) {
        None => Carried::Reset,
        Some(Conversion::Widen) => Carried::Fine,
        // A plain value read as another type. A record or an enum is carried by
        // its fields' and cases' names, so another type name changes nothing.
        Some(Conversion::Same) if old.ty != ty && !old_kind.contains('(') => Carried::Kept,
        Some(Conversion::Same) => Carried::Fine,
    }
}

/// What [`check`] says of a build, and whether the engine refuses the reload
/// whole.
#[derive(Debug, Default)]
pub struct Said {
    pub diagnostics: Vec<Diagnostic>,
    /// An edit the engine rejects the whole reload for (a new component or part,
    /// a change of who a part is sent to, of the mod's permissions): the game
    /// keeps the code it runs, so the next save is compared with that.
    pub refused: bool,
}

/// Compare a build with the shape the game runs: one diagnostic per edit that needs
/// a restart or loses saved values. `upgraded` is, for each component by name, the
/// vars its `upgrade` sets: such a var's value is the upgrade's business.
///
/// `P0970` comes in two kinds: an edit the engine refuses the whole reload for
/// ([`Said::refused`]), and one whose code it takes while one piece waits for a
/// start (a block's timer, a new amount type).
pub fn check(
    before: &ReloadShape,
    after: &ReloadShape,
    components: &[ComponentSig],
    names: &dyn Names,
    amount_ranges: &[(String, patina_syntax::TextRange, String)],
    upgraded: &BTreeMap<String, BTreeSet<String>>,
) -> Said {
    let mut out = Vec::new();
    if before.is_empty() {
        return Said::default();
    }
    let refused = std::cell::Cell::new(false);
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
    // A block's timers are the engine's, taken when the mod loads: until a
    // restart (E10), a changed one runs as it did and one taken away goes on
    // running [B4].
    for (name, form) in &before.block_timers {
        let block = name.split('.').next().unwrap_or_default();
        let holder = components.iter().find(|c| c.is_block() && c.name == block);
        match after.block_timers.get(name) {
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
                                "`{name}` runs as it did: the engine takes a block's timers when the mod loads"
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
                        "`{name}` goes on running: the engine takes a block's timers when the mod loads, and keeps them"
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
    for c in components.iter().filter(|c| c.is_component()) {
        let base = snake(&c.name);
        let known = before.parts.contains_key(&base);
        let file = c.file.as_str();
        if !known {
            out.push(
                refuses(
                    c.name_range,
                    format!(
                        "`{}` is a new component, and the engine adds components only at a start",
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
            if part != &base && !part.starts_with(&format!("{base}--")) {
                continue;
            }
            for f in &shape.fields {
                was_at.insert(f.name.as_str(), (part.as_str(), f));
            }
        }
        for p in parts(c) {
            let Some(old) = before.parts.get(&p.local_id) else {
                // A part the running code doesn't have: its first member makes it.
                let Some(&first) = p.vars.first() else {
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
                            "{what}, which adds a part (`{}`) to the component",
                            p.local_id
                        ),
                    )
                    .in_file(file),
                );
                continue;
            };
            // Who the part is sent to: only a settings part's can change, when
            // predicted code starts or stops reaching the component.
            let now = after.parts.get(&p.local_id).and_then(|s| s.replicated);
            if let (Some(was), Some(now)) = (old.replicated, now)
                && was != now
            {
                let what = match (p.settings, now) {
                    (true, true) => format!(
                        "`{}`'s settings start being sent to players' machines (predicted code reads them now)",
                        c.name
                    ),
                    (true, false) => format!(
                        "`{}`'s settings stop being sent to players' machines (no predicted code reads them any more)",
                        c.name
                    ),
                    (false, true) => {
                        format!("`{}` starts being sent to players' machines", p.local_id)
                    }
                    (false, false) => {
                        format!("`{}` stops being sent to players' machines", p.local_id)
                    }
                };
                out.push(
                    refuses(
                        c.name_range,
                        format!(
                            "{what}, and the engine changes who a part is sent to only at a start"
                        ),
                    )
                    .in_file(file),
                );
            }
        }
        let sets = |var: &str| upgraded.get(&c.name).is_some_and(|set| set.contains(var));
        let mut kept: BTreeSet<&str> = BTreeSet::new();
        for p in parts(c).iter().filter(|p| !p.settings) {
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
            for (k, &i) in p.vars.iter().enumerate() {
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
                    "publish first: `upgrade` runs only for copies a release saved, and these were saved by a development draft, which the engine carries over by name".to_string()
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
                                    "`{}` keeps coins or stacks in {lost}, which this save no longer names: that would lose them.",
                                    v.name
                                ),
                            )
                            .help(format!(
                                "keep which fields of `{}`'s value hold coins or stacks as they are, empty it in one release, and change them in the next",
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
                match carried(old, &ty, kind) {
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
                out.push(holds_removed(c.name_range, n, what).in_file(file));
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
    // A component the game runs that no script declares any more. The engine applies
    // that live: it takes the component off every entity. A script seen half saved
    // looks the same, so say it before the package is written.
    for (base, (name, file)) in &before.components {
        if after.components.contains_key(base) {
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
                        "this save removes the component `{name}`, whose `{var}` holds {what}: removing it would lose them. Empty it in one release, remove it in the next."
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
                    "this save removes the component `{name}`: every entity that has one loses it{with}"
                ),
            )
            .help("if its script is only being saved or moved, save again before the game reloads; a component that comes back later needs a restart")
            .in_file(file),
        );
    }
    if let (Some(a), Some(b)) = (&before.uses, &after.uses)
        && a != b
        && let Some(c) = components.first()
    {
        out.push(
            refuses(
                c.name_range,
                "the mod's permissions (`[permissions] uses` in mod.toml) changed".to_string(),
            )
            .in_file(&c.file),
        );
    }
    // A component that offered a trait to other mods and no longer does: their
    // queries stop finding it at the reload [X3]. (A component that is gone
    // altogether is said above.)
    for gone in before.offers.iter().filter(|o| !after.offers.contains(o)) {
        let Some((base, tr)) = gone.split_once(':') else {
            continue;
        };
        let Some(c) = components
            .iter()
            .find(|c| c.is_component() && snake(&c.name) == base)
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
            .help("a mod that asks for what offers the trait finds this component no more, from the reload on; offer it again and it is found again")
            .in_file(&c.file),
        );
    }
    if let (Some(a), Some(b)) = (&before.amounts, &after.amounts) {
        for (name, range, file) in amount_ranges {
            if b.contains(name) && !a.contains(name) {
                out.push(
                    restart(
                        *range,
                        format!(
                            "`{name}` is a new amount type, whose kind the engine reads at a start"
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

/// Q10's words for a var that holds items or coins and is gone.
fn holds_removed(range: patina_syntax::TextRange, var: &str, what: &str) -> Diagnostic {
    Diagnostic::error(
        "P0975",
        range,
        format!(
            "`{var}` holds {what}: removing it would lose them. Empty it in one release, remove it in the next."
        ),
    )
    .help("a var that holds items or coins hands them on before it goes: give them back, mail them, or burn them on purpose")
}

fn article(ty: &str) -> String {
    let vowel = ty.chars().next().is_some_and(|c| "aeiouAEIOU".contains(c));
    format!("{} {ty}", if vowel { "an" } else { "a" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_convert_as_the_engine_converts_them() {
        use Conversion::{Same, Widen};
        assert_eq!(conversion("I64", "I64"), Some(Same));
        assert_eq!(conversion("F64", "F64"), Some(Same));
        assert_eq!(conversion("I64", "F64"), Some(Widen));
        assert_eq!(conversion("U64", "F64"), Some(Widen));
        assert_eq!(conversion("F64", "I64"), None);
        assert_eq!(conversion("I64", "U64"), None);
        assert_eq!(conversion("I64", "String"), None);
        assert_eq!(conversion("I64", "Option(I64)"), Some(Widen));
        assert_eq!(conversion("I64", "Option(F64)"), Some(Widen));
        assert_eq!(conversion("Option(I64)", "I64"), None);
        assert_eq!(conversion("Option(I64)", "Option(F64)"), Some(Widen));
        assert_eq!(conversion("Enum(a|b)", "Enum(b|a|c)"), Some(Same));
        assert_eq!(conversion("Enum(a|b)", "Option(Enum(a|b))"), Some(Widen));
        assert_eq!(conversion("Enum(a|b)", "I64"), None);
        assert_eq!(
            conversion("Record(x:I64)", "Record(x:I64|y:F64)"),
            Some(Same)
        );
        assert_eq!(conversion("Record(x:I64)", "Enum(x)"), None);
        assert_eq!(
            conversion("AssetRef(manifold:item)", "AssetRef(manifold:item)"),
            Some(Same)
        );
        assert_eq!(
            conversion("AssetRef(manifold:item)", "AssetRef(manifold:tag)"),
            None
        );
    }

    #[test]
    fn a_shape_reads_back_from_its_text() {
        let field = |name: &str, ty: &str, kind: Option<&str>| FieldShape {
            name: name.into(),
            ty: ty.into(),
            kind: kind.map(str::to_string),
            holds: None,
            cells: None,
        };
        let mut shape = ReloadShape {
            uses: Some(vec!["gameplay.presentation".into(), "entity.others".into()]),
            amounts: Some(vec![]),
            offers: vec![],
            ..Default::default()
        };
        shape.components.insert(
            "door_log".into(),
            ("DoorLog".into(), "scripts/my door log.pta".into()),
        );
        shape.parts.insert(
            "door_log".into(),
            PartShape {
                fields: vec![],
                replicated: Some(false),
                ..Default::default()
            },
        );
        shape.parts.insert(
            "door_log--public".into(),
            PartShape {
                fields: vec![
                    field("openings", "int", Some("I64")),
                    field("phase", "Phase?", Some("Option(Enum(a|b))")),
                    field("old", "time", None),
                ],
                replicated: Some(true),
                version: Some(3),
                draft: true,
            },
        );
        let text = shape.to_text();
        assert_eq!(
            text,
            "patina-reload-shape 2\nuses gameplay.presentation entity.others\namounts \ncomponent door_log DoorLog scripts/my door log.pta\npart door_log server ?\npart door_log--public replicated 3 draft\nfield openings int I64\nfield phase Phase? Option(Enum(a|b))\nfield old time ?\n"
        );
        assert_eq!(ReloadShape::from_text(&text), Some(shape.clone()));
        // Format 1, from before D09, gives no versions.
        let one = text
            .replace("patina-reload-shape 2", "patina-reload-shape 1")
            .replace(" server ?", " server")
            .replace(" replicated 3 draft", " replicated");
        let mut unversioned = shape;
        for part in unversioned.parts.values_mut() {
            part.version = None;
            part.draft = false;
        }
        assert_eq!(ReloadShape::from_text(&one), Some(unversioned));
        assert_eq!(
            ReloadShape::from_text("patina-reload-shape 2\npart a server 1 drafted\n"),
            None
        );
        // Permissions not known are not "none".
        let unknown = ReloadShape::default();
        assert_eq!(ReloadShape::from_text(&unknown.to_text()), Some(unknown));
        assert_eq!(ReloadShape::from_text("patina-reload-shape 3\n"), None);
        assert_eq!(
            ReloadShape::from_text("patina-reload-shape 1\nwhat\n"),
            None
        );
    }

    /// What a var holds, and the cells of their own it keeps that in (D11): the
    /// cells are written only when there are some, so a shape with no struct
    /// holding more than one is the text it always was.
    #[test]
    fn a_shape_says_which_cells_a_var_keeps_its_items_in() {
        let holding = |name: &str, cells: &[&str]| FieldShape {
            name: name.into(),
            ty: "[int:Sale]".into(),
            kind: Some("List(Record(key:I64|value:U64))".into()),
            holds: Some("items".into()),
            cells: Some(cells.iter().map(|c| c.to_string()).collect()),
        };
        let mut shape = ReloadShape::default();
        shape.parts.insert(
            "house".into(),
            PartShape {
                fields: vec![holding("lots", &[]), holding("sales", &["price", "item"])],
                replicated: Some(false),
                version: Some(1),
                draft: false,
            },
        );
        let text = shape.to_text();
        assert_eq!(
            text,
            "patina-reload-shape 2\npart house server 1\nfield lots [int:Sale] List(Record(key:I64|value:U64)) items\nfield sales [int:Sale] List(Record(key:I64|value:U64)) items @price,item\n"
        );
        assert_eq!(ReloadShape::from_text(&text), Some(shape));
        let named = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        assert_eq!(
            lost_cells(
                "sales",
                &named(&["price", "item", "extra"]),
                &named(&["price", "item"])
            ),
            ["sales/<key>/extra"]
        );
        assert_eq!(
            lost_cells("lots", &[], &named(&["item", "bonus"])),
            ["lots/<key>"]
        );
        assert_eq!(
            lost_cells("sales", &named(&["price", "item"]), &[]),
            ["sales/<key>/price", "sales/<key>/item"]
        );
        assert!(
            lost_cells(
                "sales",
                &named(&["price", "item"]),
                &named(&["price", "item", "gift"])
            )
            .is_empty()
        );
    }

    /// Names for a shape with no type of the host's in it.
    struct Plain;
    impl patina_sema::Names for Plain {
        fn host_type_name(&self, _: u16) -> String {
            "?".into()
        }
        fn enum_name(&self, _: u16) -> String {
            "?".into()
        }
        fn component_name(&self, _: u16) -> String {
            "?".into()
        }
        fn amount_name(&self, _: u16) -> String {
            "?".into()
        }
    }

    /// The block `Bloom`'s components, its timers written as `timers`.
    fn bloom(timers: &str, grow_time: &str) -> Vec<ComponentSig> {
        use patina_sema::blocks::{BlockDef, PropDef, PropKind};
        let src = format!(
            "block Bloom {{
    let grow_time = {grow_time}
{timers}}}
"
        );
        let mut assets = patina_sema::Assets::default();
        assets.add_block(BlockDef {
            key: "t:bloom".into(),
            file: "bloom.ron".into(),
            key_range: Default::default(),
            properties: vec![PropDef {
                name: "stage".into(),
                kind: PropKind::Int { min: 0, max: 4 },
                default: "0".into(),
                range: Default::default(),
            }],
            add_at: None,
            has_properties: true,
            needs_comma: false,
            settings: vec![],
            traits: vec![],
            states: vec![],
            parts: vec![],
        });
        let t = patina_interp::front::typed(&src, &assets);
        let errors: Vec<_> = t.diagnostics.iter().filter(|d| d.is_error()).collect();
        assert!(errors.is_empty(), "{errors:#?}");
        t.components
    }

    fn shape(components: &[ComponentSig]) -> ReloadShape {
        ReloadShape::of(
            components,
            &Plain,
            &[],
            &[],
            &BTreeMap::new(),
            &[],
            &[],
            &BTreeMap::new(),
            &[],
        )
    }

    #[test]
    fn a_block_timer_is_kept_until_a_restart() {
        let both = "    on every ~grow_time {
        return
    }
    on every 2s {
        return
    }
";
        let before = shape(&bloom(both, "8min"));
        assert_eq!(
            before
                .block_timers
                .get("Bloom.every ~grow_time")
                .map(String::as_str),
            Some("memoryless:grow_time*1@480")
        );
        // The forms go with the component and read back.
        assert_eq!(
            ReloadShape::from_text(&before.to_text()),
            Some(before.clone())
        );
        // The same code: nothing to say.
        let same = bloom(both, "8min");
        assert!(
            check(&before, &shape(&same), &same, &Plain, &[], &BTreeMap::new())
                .diagnostics
                .is_empty()
        );
        // The setting's default changed, and the exact timer went: the engine keeps
        // both as they were until a restart (E10).
        let one = "    on every ~grow_time {
        return
    }
";
        let after = bloom(one, "10min");
        let said = check(
            &before,
            &shape(&after),
            &after,
            &Plain,
            &[],
            &BTreeMap::new(),
        );
        // The engine takes the code: these wait for a start, and the reload is not
        // refused.
        assert!(!said.refused);
        let messages: Vec<&str> = said
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "this edit needs a restart: `Bloom.every 2s` goes on running: the engine takes a block's timers when the mod loads, and keeps them",
                "this edit needs a restart: `Bloom.every ~grow_time` runs as it did: the engine takes a block's timers when the mod loads",
            ],
            "{said:#?}"
        );
        assert!(
            said.diagnostics
                .iter()
                .all(|d| d.code == "P0970" && d.file == "scripts/t.pta")
        );
    }
}
