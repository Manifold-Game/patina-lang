//! The incremental database (docs/compiler-architecture.md, "The database: queries with
//! early cutoff").
//!
//! Inputs are the mod's files; every stage is a memoised query keyed by what it reads:
//!
//! | Query | Keyed by | So that |
//! |---|---|---|
//! | parse | the file's text | an unchanged file is not reparsed |
//! | items | the file's path and text, and the types the mod's files see | |
//! | check | the body's text and everything the mod declares, positions aside | an edit to one body checks only that body |
//! | lower | the checked body, its first line and the text its lines are counted in | an unchanged body is not lowered again |
//!
//! A checked body is stored relative to its own start, so text added above a handler
//! reuses its check. Linking a module from cached functions is cheap; the wasm and
//! unit encoders run on every build.
//!
//! **A key leaves nothing out.** A stale result reused is a unit that does not
//! match the source, so each key is built so that it cannot be incomplete, not by
//! listing what a stage happens to read today:
//!
//! - what the mod declares is hashed field by field with full patterns ([`shape`]):
//!   a new field does not compile until it is hashed;
//! - a cached check that kept a position outside its own body is also keyed by every
//!   declared position, and so is reused only while nothing moved;
//! - lowering is handed a line table made from the key's own values, so it cannot
//!   read a line the key does not hold;
//! - with [`Db::set_verify`], every reused result is computed again and compared
//!   (`P0991` when they differ). The tests run with it on.
//!
//! The same database serves `patina watch` and the language server (`patina lsp`),
//! which checks on every edit ([`Db::check`]) and keeps what a check knows
//! ([`Analysis`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use patina_backend::{
    BodyRef, HostBackend, HostMemory, LinkInput, Linked, NamesIn, SavedPart, ShapeLedger, ViewsIn,
};
use patina_ir::lower::{Lowered, lower_body};
use patina_ir::{SourceFile, frame};
use patina_sema::dialect::{
    MadeIn, MarkedValue, MarksIn, ModBodies, ModOutputs, ModSigs, Summaries, ValueMark,
};
use patina_sema::interface::marks as interface_marks;
use patina_sema::surface::{KindClass, Words};
use patina_sema::{
    Assets, BodySyntax, CheckCx, Diagnostic, FileItems, HostPrelude, Interface, ItemCx, TypedBody,
    UnitSig, check_body, file_items,
};
use patina_syntax::{LineIndex, Parse, ast, parse_file};

pub mod interface_check;
pub mod reload;
mod sha;
mod shape;
pub use interface_check::check_interface;
pub use reload::ReloadShape;
pub use sha::sha256;
use shape::{Key, Sides, key};

/// How many builds a cached result outlives its last use.
const KEPT_BUILDS: u64 = 8;

/// Memoised results by key, each with the build that last used it.
struct Cache<V> {
    map: HashMap<Key, (Arc<V>, u64)>,
}

impl<V> Cache<V> {
    fn new() -> Self {
        Cache {
            map: HashMap::new(),
        }
    }

    fn get(&mut self, key: Key, build: u64) -> Option<Arc<V>> {
        let (v, used) = self.map.get_mut(&key)?;
        *used = build;
        Some(Arc::clone(v))
    }

    fn insert(&mut self, key: Key, value: Arc<V>, build: u64) {
        self.map.insert(key, (value, build));
    }

    fn clear(&mut self) {
        self.map.clear();
    }

    /// Drop what no build has used for [`KEPT_BUILDS`] builds: a long `watch` keeps
    /// what an undo may want back, not every body ever typed.
    fn sweep(&mut self, build: u64) {
        self.map.retain(|_, (_, used)| *used + KEPT_BUILDS > build);
    }
}

/// A unit's older vars: those an upgrade reads, with their types, and those it can't,
/// with the types their release saved them as.
type OldVars = (Vec<(String, patina_sema::Ty)>, Vec<(String, String)>);

/// A type as the shape ledger spells it (`int`, `time`), for what an upgrade can
/// read: the plain types a saved copy carries.
fn ledger_type(name: &str) -> Option<patina_sema::Ty> {
    use patina_sema::Ty;
    Some(match name {
        "int" => Ty::Int,
        "float" => Ty::Float,
        "bool" => Ty::Bool,
        "time" => Ty::Time,
        "distance" => Ty::Distance,
        "angle" => Ty::Angle,
        "string" => Ty::Str,
        "text" => Ty::Text,
        _ => return None,
    })
}

/// The cases of a plain enum's declared kind, `Enum(a|b|c)` [O5; versioning-2]: none
/// for another kind, or an enum whose cases carry values.
fn saved_cases(kind: &str) -> Option<Vec<String>> {
    let inner = kind.strip_prefix("Enum(")?.strip_suffix(')')?;
    if inner.contains('(') {
        return None;
    }
    Some(inner.split('|').map(str::to_string).collect())
}

/// What each dependency's surface declares `pub`, by mod: what an `import` may name
/// [D6, X1].
fn surface_names(
    host: Words<'_>,
    surfaces: &[(String, String, String, Arc<Parse>)],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, module, _, parse) in surfaces {
        let names = out.entry(module.clone()).or_default();
        if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
            let declared = [
                KindClass::Attached,
                KindClass::PerHandle,
                KindClass::Conserved,
            ]
            .into_iter()
            .flat_map(|class| host.items(sf, class))
            .filter_map(|k| k.name());
            names.extend(
                declared
                    .chain(sf.enums().filter_map(|e| e.name()))
                    .chain(sf.structs().filter_map(|x| x.name()))
                    .chain(sf.traits().filter_map(|t| t.name()))
                    .chain((sf.type_aliases().filter(|a| a.is_pub())).filter_map(|a| a.name()))
                    .map(|n| n.text.clone()),
            );
        }
    }
    out
}

/// The body of a handler whose code waits: it starts the function its code became,
/// handing on its values [M2].
fn starter(ci: usize, comp: &UnitSig, hi: usize, fi: usize, hs: ast::Handler<'_>) -> TypedBody {
    use patina_sema::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt};
    let h = &comp.handlers[hi];
    let f = &comp.fns[fi];
    let range = hs.body().map_or(hs.range(), |b| b.range());
    let start = hs.keyword().map_or(hs.range().start, |k| k.range.start);
    let locals: Vec<Local> = h
        .params
        .iter()
        .map(|p| Local {
            name: p.name.clone(),
            ty: p.ty,
            mutable: false,
            range: p.name_range,
        })
        .collect();
    let params: Vec<LocalId> = (0..locals.len() as u32).map(LocalId).collect();
    // A handler of a placed thing's event is told first which thing raised it; that
    // is the handler's to look at, not the function's it starts.
    let told = usize::from(h.source.is_some());
    let args = params
        .iter()
        .zip(&h.params)
        .skip(told)
        .map(|(id, p)| Expr {
            kind: ExprKind::Local(*id),
            ty: p.ty,
            range: p.name_range,
        })
        .collect();
    TypedBody {
        qualified: h.qualified.clone(),
        unit: comp.name.clone(),
        unit_index: ci as u16,
        kind: BodyKind::Handler,
        event: h.event.clone(),
        locals,
        params,
        ret: patina_sema::Ty::Unit,
        fails: None,
        stmts: h
            .source
            .map(|setting| patina_sema::check::source_filter(comp, setting, LocalId(0), range))
            .into_iter()
            .chain([Stmt::Expr(Expr {
                kind: ExprKind::Start {
                    unit: ci as u16,
                    func: fi,
                    qualified: f.qualified.clone(),
                    args,
                    params: h.params.iter().skip(told).map(|p| p.ty).collect(),
                },
                ty: patina_sema::Ty::Task,
                range,
            })])
            .collect(),
        range,
        header: patina_syntax::TextRange::new(start, range.start.max(start)),
    }
}

/// How much a build recomputed: what the early cutoff saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub parsed: usize,
    pub checked: usize,
    pub checks_reused: usize,
    pub lowered: usize,
    pub lowers_reused: usize,
}

#[derive(PartialEq)]
struct CheckedBody {
    /// Ranges relative to the handler's start.
    body: TypedBody,
    /// Each diagnostic, and whether its ranges are relative to the handler's start
    /// (they move with the body) or the file's own (one that points outside the
    /// body's text is kept as it was given).
    diagnostics: Vec<(Diagnostic, bool)>,
    /// The check kept a position outside its own body's text: every declared
    /// position and the body's start when it ran. It is reused only while those are
    /// the same, since moving such a position with the body would be wrong.
    places: Option<Key>,
}

/// A body of the mod, as the build holds it: its unit, which body, its typed
/// code and its file.
type Body = (usize, BodyRef, TypedBody, String);

/// The copies of the mod's generic functions its calls ask for, each in its generic
/// function's file, and the generic functions reached only through copies, which
/// are left out [X3; generics per type].
fn copies_of(
    units: &[UnitSig],
    prelude: &HostPrelude,
    bodies: &[Body],
) -> (Vec<Body>, Vec<(usize, usize)>) {
    use patina_sema::instances;
    let generic = |c: u16, f: usize| {
        bodies
            .iter()
            .find(|(ci, which, ..)| *ci == usize::from(c) && *which == BodyRef::Fn(f))
    };
    let made = instances::all(
        units,
        prelude,
        bodies.iter().map(|(_, _, b, _)| b),
        &|c, f| generic(c, f).map(|(_, _, b, _)| b),
    );
    if made.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let copies: Vec<Body> = made
        .into_iter()
        .enumerate()
        .filter_map(|(k, (r, body))| {
            let (_, _, _, file) = generic(r.unit, r.func)?;
            Some((
                usize::from(r.unit),
                BodyRef::Instance(r.func, k),
                body,
                file.clone(),
            ))
        })
        .collect();
    let all: Vec<(u16, Option<usize>, &TypedBody)> = bodies
        .iter()
        .map(|(ci, which, b, _)| {
            let f = match which {
                BodyRef::Fn(fi) => Some(*fi),
                _ => None,
            };
            (*ci as u16, f, b)
        })
        .chain(copies.iter().map(|(ci, _, b, _)| (*ci as u16, None, b)))
        .collect();
    let left_out = instances::left_out(units, prelude, &all)
        .into_iter()
        .map(|(c, f)| (usize::from(c), f))
        .collect();
    (copies, left_out)
}

/// Whether `d` holds a position that does not move with the body whose text is
/// `own`: one outside it, or a label, which may point into another file.
fn points_outside(d: &Diagnostic, own: patina_syntax::TextRange) -> bool {
    let outside = |r: patina_syntax::TextRange| r.start < own.start || r.end > own.end;
    outside(d.range)
        || !d.labels.is_empty()
        || !d.elsewhere.is_empty()
        || d.fixes
            .iter()
            .any(|f| f.edits.iter().any(|e| outside(e.range)))
}

/// A line table for the text from the start of line `line` (at byte `line_start`) to
/// the end of `stretch`: every place in that stretch has the line and column it has
/// in the file. What comes before is filler with the same number of lines, so
/// nothing of the file outside the stretch can be read from it.
fn line_table(line: u32, line_start: u32, stretch: &str) -> LineIndex {
    let breaks = (line - 1) as usize;
    let mut text = String::with_capacity(line_start as usize + stretch.len());
    text.push_str(&" ".repeat(line_start as usize - breaks));
    text.push_str(&"\n".repeat(breaks));
    text.push_str(stretch);
    LineIndex::new(&text)
}

/// Two places a paused call of `qualified` can be resumed at that got one id: its
/// wait sites, its start among them. The engine keeps a paused call by its function
/// and site ids, so a call paused at one would be resumed at the other. Ids are
/// hashes of what each wait says, 32 bits wide: a clash is unlikely, and when it
/// happens it must not link. Returns each clash as a sentence.
pub fn site_clashes(qualified: &str, sites: &[patina_ir::lower::WaitSite]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, a) in sites.iter().enumerate() {
        for b in &sites[i + 1..] {
            if a.site == b.site && (a.name.as_str(), a.line) != (b.name.as_str(), b.line) {
                out.push(format!(
                    "`{}` on line {} and `{}` on line {} of `{qualified}` got one id",
                    a.name, a.line, b.name, b.line
                ));
            }
        }
    }
    out
}

/// A diagnostic of `qualified` that a move by its body's place took out of its
/// file: a compiler bug, said where the body starts.
fn moved_out(qualified: &str, start: u32) -> Diagnostic {
    Diagnostic::error(
        "P0991",
        patina_syntax::TextRange::new(start, start),
        format!(
            "the compiler moved a diagnostic of `{qualified}` out of its file (a compiler bug)"
        ),
    )
}

/// One mistake is said once: a later stage's diagnostic at exactly a syntax
/// error's token (`component match { … }`: a keyword as a name, and not
/// Capitalized) is that error's, and is dropped (docs/compiler-architecture.md,
/// "Error reporting").
pub fn said_once(diagnostics: &mut Vec<Diagnostic>) {
    let syntax: Vec<(String, patina_syntax::TextRange)> = diagnostics
        .iter()
        .filter(|d| d.code == "P0101" || d.code == "P0102")
        .map(|d| (d.file.clone(), d.range))
        .collect();
    if syntax.is_empty() {
        return;
    }
    diagnostics.retain(|d| {
        d.code == "P0101"
            || d.code == "P0102"
            || !syntax
                .iter()
                .any(|(file, range)| *file == d.file && *range == d.range)
    });
}

/// Two functions that wait whose ids are one: the engine keeps a paused call by its
/// function's id (a 32-bit hash of its name), so a call paused in one would be
/// resumed in the other. `seen` holds the ids of the functions met so far, and
/// takes this one's; the clash, as a sentence, when there is one.
pub fn function_clash(
    seen: &mut BTreeMap<u32, String>,
    sites: &[patina_ir::lower::WaitSite],
) -> Option<String> {
    let w = sites.first()?;
    match seen.get(&w.function) {
        Some(other) if *other != w.function_name => {
            Some(format!("`{other}` and `{}` got one id", w.function_name))
        }
        Some(_) => None,
        None => {
            seen.insert(w.function, w.function_name.clone());
            None
        }
    }
}

/// A lowered body as text: what two lowerings of one body must agree on.
fn lowered_text(l: &Lowered) -> String {
    format!(
        "{}{:?}{:?}{:?}{:?}",
        patina_ir::print::function(&l.function),
        l.data,
        l.sites,
        l.label,
        l.sites_wait
    )
}

/// The result of a build.
pub struct Build {
    /// Every diagnostic, files in order. A build with an error has no `linked`.
    pub diagnostics: Vec<Diagnostic>,
    pub linked: Option<Linked>,
    pub stats: Stats,
    /// The ledger with this build's drafts recorded: what `patina publish` writes
    /// when it publishes this build (D09). A build never writes it.
    pub ledger: ShapeLedger,
    /// The parts whose shape no release has had, by local id: each declares a
    /// draft of its next version, unless the build is a release ([`Db::set_release`]).
    pub drafts: Vec<String>,
}

impl Build {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

/// What a check knows of the mod, for the language server: its files and their
/// trees, what it declares, the prelude its code sees and every typed body. Kept by a
/// check-only build when asked ([`Db::set_keep_analysis`]), moved there, not copied.
pub struct Analysis {
    /// The backend the mod was checked by: what its data files mean
    /// ([`HostBackend::data_files`]) and which of its state is saved.
    pub backend: Arc<dyn HostBackend>,
    pub mod_id: String,
    /// The mod's own scripts, then its dependencies' surfaces (`deps/<mod>.pta`):
    /// path, text and tree.
    pub files: Vec<(String, String, Arc<Parse>)>,
    /// How many of [`Self::files`] are the mod's own.
    pub own_files: usize,
    /// The mod's units, blocks and holders, then a dependency's `pub`
    /// units (each with `foreign` set).
    pub units: Vec<UnitSig>,
    /// The host's prelude with the mod's and its dependencies' types declared.
    pub prelude: HostPrelude,
    pub assets: Assets,
    pub conserved: Vec<String>,
    /// Every checked body: its unit, which body, the body, its file.
    pub bodies: Vec<(usize, BodyRef, TypedBody, String)>,
    /// The mod's screen and HUD files as this check read them, by path in the mod
    /// (`assets/ui/hud/counter.ui.ron`): what a rename follows into [C5].
    pub views: Vec<(String, String)>,
    /// The mod's archetype files and patches of archetypes as this check read them,
    /// by path in the mod (`data/archetypes/magpie.ron`): a renamed unit's keys
    /// follow into them [the owner's decision, 2026-12-05].
    pub archetypes: Vec<(String, String)>,
    /// Every `Script("…")` the mod's data files write (a quest's
    /// `Check(Script("world.Homes.has_bed"))`), by file and where inside its quotes:
    /// a renamed function, or its unit, follows into them, as into brain files
    /// [Q1; the owner's decision, 2026-12-05].
    pub scripts: Vec<patina_sema::data::ScriptUse>,
}

impl Analysis {
    /// The names an editor shows types with: the mod's and the prelude's, a host's
    /// type the mod's hides as "engine's Body" ([`patina_sema::ty::Shown`]).
    pub fn names(&self) -> patina_sema::ty::Shown<CheckCx<'_>> {
        patina_sema::ty::Shown(CheckCx {
            units: &self.units,
            prelude: &self.prelude,
            assets: &self.assets,
            conserved: &self.conserved,
            dialect: self.backend.dialect(),
        })
    }

    /// The marked values of the file `path` ([`ValueMark`]), in source order: where
    /// its unique values are spent (the core's), and what the host's rules mark
    /// ([`patina_sema::dialect::Dialect::value_marks`]). A value with two marks is
    /// listed once for each. An editor shows them as semantic-token modifiers.
    pub fn value_marks(&self, path: &str) -> Vec<MarkedValue> {
        let cx = CheckCx {
            units: &self.units,
            prelude: &self.prelude,
            assets: &self.assets,
            conserved: &self.conserved,
            dialect: self.backend.dialect(),
        };
        let mut out: Vec<MarkedValue> = Vec::new();
        for (ci, _, body, file) in self.bodies.iter().filter(|b| b.3 == path) {
            let Some(unit) = self.units.get(*ci) else {
                continue;
            };
            let spent = patina_sema::unique::spent(
                cx,
                &patina_sema::unique::BodyIn {
                    unit,
                    kind: body.kind,
                    qualified: &body.qualified,
                    locals: &body.locals,
                    params: &body.params,
                    stmts: &body.stmts,
                    range: body.range,
                    code: None,
                },
            );
            out.extend(spent.into_iter().map(|range| MarkedValue {
                file: file.clone(),
                range,
                mark: ValueMark::Spent,
            }));
        }
        let bodies: Vec<patina_sema::dialect::BodyIn<'_>> = self
            .bodies
            .iter()
            .map(|(ci, which, body, file)| patina_sema::dialect::BodyIn {
                unit: *ci,
                which: *which,
                body,
                file,
            })
            .collect();
        let host = self.backend.dialect().value_marks(&MarksIn {
            prelude: &self.prelude,
            units: &self.units,
            bodies: &bodies,
        });
        out.extend(host.into_iter().filter(|m| m.file == path));
        out.sort_by_key(|m| (m.range.start, m.range.end, m.mark));
        out.dedup();
        out
    }

    /// The text of the file `path` as this check read it.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.files
            .iter()
            .find(|(p, ..)| p == path)
            .map(|(_, t, _)| t.as_str())
    }
}

pub struct Db {
    /// The host's backend: what the mod is checked against and linked by.
    pub backend: Arc<dyn HostBackend>,
    prelude: HostPrelude,
    /// The assets the mod can name (its own and its dependencies').
    assets: Assets,
    /// The platform nodes the mod's own operations use (`[permissions] uses`).
    uses: Vec<String>,
    /// The mod's `mod.toml` as written, for the fix that adds a permission to it
    /// (P0445); none when the build has no such file.
    manifest: Option<String>,
    /// Scripts by path relative to the mod root (`scripts/counter.pta`).
    files: BTreeMap<String, String>,
    /// Screen and HUD files by path (`assets/ui/hud/counter.ui.ron`).
    views: BTreeMap<String, String>,
    /// Data files of the kinds the scripts declare, by path under `data/`
    /// (`quests/harvest.ron`) [Q2].
    data: BTreeMap<String, String>,
    /// The namespace the mod declares its keys in, when its `mod.toml` names one
    /// other than its id.
    namespace: Option<String>,
    parses: Cache<Parse>,
    items: Cache<FileItems>,
    checks: Cache<CheckedBody>,
    lowers: Cache<Lowered>,
    /// The host's own surface, hashed once ([`shape::host`]).
    host_shape: Key,
    /// Builds so far: the clock the caches age by.
    builds: u64,
    /// The shape of the last build that linked: what a watched game runs.
    last: Option<ReloadShape>,
    /// Compute every reused result again and compare ([`Db::set_verify`]).
    verify: bool,
    /// The `pub` surface of each mod this one depends on, by the mod's id [X1,
    /// X6]: what the build sees of them, and all it sees.
    interfaces: BTreeMap<String, Interface>,
    /// The last build's functions that compute only, by unit and function
    /// name [H3]: what the mod's surface marks ([`Db::interface`]).
    computes_only: BTreeSet<(String, String)>,
    /// What each of the last build's functions reads and changes, as its published
    /// interface says it, by unit and function name [X6; Q40]
    /// ([`Db::published_interface`]).
    effects: BTreeMap<(String, String), String>,
    /// The last build's functions' surface marks (the host dialect's words), by
    /// holder and function name [K3; base-lib-4]: what the surface writes.
    marks: BTreeMap<(String, String), Vec<String>>,
    /// The mod's own functions that wait, by unit and name: marked on its
    /// surface (`@waits`) [M3, X4].
    waiting: BTreeSet<(String, String)>,
    /// Each file that names a dependency's types, with each named by its mod, from the
    /// last check-only build: what the mod's interface is written from
    /// ([`patina_sema::interface::named_by_mod`]).
    named_by_mod: BTreeMap<String, String>,
    /// The dependencies `mod.toml` marks `optional = true`, by id [X5].
    optional_deps: BTreeSet<String>,
    /// A contract mod (its `kind` is contract): traits, enums and structs, no
    /// code [X2].
    contract: bool,
    /// The build stops once the mod is checked, before lowering: a surface's
    /// check.
    check_only: bool,
    /// What the host's checker rules keep of the mod from one build to the next
    /// ([`patina_sema::dialect::DialectMemory`]): Manifold's, what the last build's
    /// brain files named [H2].
    dialect_memory: patina_sema::dialect::DialectMemory,
    /// What the backend keeps of the mod from one build to the next
    /// ([`HostMemory`]): Manifold's, what the last build's screen files showed of
    /// the mod's vars [C5].
    host_memory: HostMemory,
    /// Keep what a check-only build knows ([`Db::set_keep_analysis`]).
    keep_analysis: bool,
    /// Build a release: no part declares a draft ([`Db::set_release`]).
    release: bool,
    /// What the last check-only build knew, when kept.
    analysis: Option<Arc<Analysis>>,
}

impl Db {
    pub fn new(backend: Arc<dyn HostBackend>) -> Self {
        let prelude = backend.prelude();
        let host_memory = backend.new_memory();
        let dialect_memory = backend.dialect().new_memory();
        debug_assert_eq!(
            patina_sema::dialect::check_codes(backend.dialect()),
            Ok(()),
            "a host declares its own codes, once each"
        );
        Db {
            host_shape: shape::host(&prelude),
            prelude,
            assets: Assets::default(),
            uses: Vec::new(),
            manifest: None,
            backend,
            files: BTreeMap::new(),
            views: BTreeMap::new(),
            data: BTreeMap::new(),
            namespace: None,
            parses: Cache::new(),
            items: Cache::new(),
            checks: Cache::new(),
            lowers: Cache::new(),
            builds: 0,
            last: None,
            verify: std::env::var_os("PATINA_VERIFY_REUSE").is_some_and(|v| v == "1"),
            interfaces: BTreeMap::new(),
            computes_only: BTreeSet::new(),
            named_by_mod: BTreeMap::new(),
            effects: BTreeMap::new(),
            marks: BTreeMap::new(),
            waiting: BTreeSet::new(),
            optional_deps: BTreeSet::new(),
            contract: false,
            check_only: false,
            dialect_memory,
            host_memory,
            keep_analysis: false,
            release: false,
            analysis: None,
        }
    }

    /// Check the mod and stop before lowering: what an editor asks on every edit.
    /// The diagnostics are the front end's (no lowering, link or reload check);
    /// with [`Db::set_keep_analysis`], [`Db::analysis`] is this check's.
    pub fn check(&mut self, mod_id: &str, ledger: &ShapeLedger) -> Build {
        self.check_only = true;
        let checked = self.build(mod_id, ledger);
        self.check_only = false;
        checked
    }

    /// Keep what each check-only build knows of the mod: its trees, declarations
    /// and typed bodies, for a language server's hover and definition.
    pub fn set_keep_analysis(&mut self, on: bool) {
        self.keep_analysis = on;
        if !on {
            self.analysis = None;
        }
    }

    /// What the last check-only build knew, when kept ([`Db::set_keep_analysis`]).
    pub fn analysis(&self) -> Option<Arc<Analysis>> {
        self.analysis.clone()
    }

    /// Drop what no recent build used. Every build ends here, whether it linked or
    /// not: an editor checking on every edit never links, and would otherwise keep
    /// every body it was ever given.
    fn sweep(&mut self, build: u64) {
        self.parses.sweep(build);
        self.items.sweep(build);
        self.checks.sweep(build);
        self.lowers.sweep(build);
    }

    /// The mods this one depends on, each by its `pub` surface: the whole list,
    /// replacing the one before. A dependency that declares nothing `pub` is
    /// still listed ([`Interface::empty`]): a mod that is not here is unknown to
    /// the build [X1].
    pub fn set_interfaces(&mut self, interfaces: Vec<Interface>) {
        self.interfaces = interfaces
            .into_iter()
            .map(|i| (i.module.clone(), i))
            .collect();
    }

    /// The `pub` surface of the mod this database holds, as `mod_id`: what a mod
    /// that depends on it is given ([`Db::set_interfaces`]). It is the files'
    /// declarations and nothing of their bodies, but for which functions compute
    /// only [H3]: that needs the mod checked, a check that stops before lowering.
    /// The host's words, as this database reads every mod's files: its backend's
    /// surface profile.
    pub fn host_words(&self) -> Words<'_> {
        self.prelude.words()
    }

    /// A mod with an error says no function computes only.
    /// Whether any of the mod's files could declare something `pub`: without the
    /// word, its surface is empty, and [`Db::interface`]'s check is not needed.
    pub fn may_be_public(&self) -> bool {
        self.files.values().any(|t| t.contains("pub "))
    }

    /// The mod's surface as a release publishes it (`.patina/interface.pta`): its
    /// [`Db::interface`], each `pub fn` with the marks that say what it reads and
    /// changes (`@reads(…) @changes(…)`) on a line just above it [X6; Q40]. A dependent builds against the surface without
    /// them; the line is for the people who read the release.
    pub fn published_interface(&mut self, mod_id: &str) -> Interface {
        let mut surface = self.interface(mod_id);
        let effects = std::mem::take(&mut self.effects);
        let words: Vec<&str> = self
            .prelude
            .surface
            .kind_words(KindClass::Attached)
            .collect();
        surface.text = patina_sema::effects::mark(&surface.text, &effects, &words);
        surface
    }

    pub fn interface(&mut self, mod_id: &str) -> Interface {
        self.check_only = true;
        let checked = self.build(mod_id, &ShapeLedger::default());
        self.check_only = false;
        let (computes, waits, marks) = if checked.has_errors() {
            (BTreeSet::new(), BTreeSet::new(), BTreeMap::new())
        } else {
            (
                std::mem::take(&mut self.computes_only),
                std::mem::take(&mut self.waiting),
                std::mem::take(&mut self.marks),
            )
        };
        let mut stats = Stats::default();
        let paths: Vec<String> = self.files.keys().cloned().collect();
        let parsed: Vec<(String, String, Arc<Parse>)> = paths
            .into_iter()
            .map(|path| {
                let text = self.files[&path].clone();
                let parse = self.parse(&text, &mut stats);
                match self.named_by_mod.remove(&path) {
                    Some(text) => {
                        let parse = self.parse(&text, &mut stats);
                        (path, text, parse)
                    }
                    None => (path, text, parse),
                }
            })
            .collect();
        let files: Vec<(&str, &str, &patina_syntax::SyntaxNode)> = parsed
            .iter()
            .map(|(path, text, parse)| (path.as_str(), text.as_str(), &parse.tree))
            .collect();
        // Each `pub` per-handle unit's type key, from the host's data (Manifold's
        // block definition its script is typed from): a dependent asks a found unit
        // by it [X5].
        let assets = &self.assets;
        let host = self.prelude.words();
        let dialect = self.backend.dialect();
        let words: Vec<&str> = self
            .prelude
            .surface
            .kind_words(KindClass::PerHandle)
            .collect();
        Interface::of_marked(mod_id, host, &files, &computes, &waits, &marks)
            .in_namespace(self.namespace.as_deref())
            .with_handle_keys(&words, |name| dialect.handle_key(assets, name))
    }

    /// Check the database's own reuse: every result a build takes from a cache is
    /// computed again and compared, and a difference is error `P0991` (a compiler
    /// bug: a key that leaves out something its stage reads). Slower, so off unless
    /// asked for here or with `PATINA_VERIFY_REUSE=1`; the tests run with it on.
    pub fn set_verify(&mut self, on: bool) {
        self.verify = on;
    }

    pub fn verifies(&self) -> bool {
        self.verify
    }

    /// Build releases (`patina publish`, D09): a part whose shape no release has had
    /// declares its next version as released, not as a draft, and the ledger the
    /// build gives records it. Off: a development build, whose such parts are drafts.
    pub fn set_release(&mut self, on: bool) {
        self.release = on;
    }

    /// What the game runs, for the next build's reload check: the shape of the last
    /// build that linked (`patina watch` and the studio keep it). The driver gives
    /// the shape the folder's component carries (`ReloadShape::from_component`) to
    /// a database that has built nothing yet. With none set, a build compares with
    /// what the ledger last recorded of every part.
    pub fn set_running(&mut self, shape: Option<ReloadShape>) {
        self.last = shape;
    }

    /// What the next build's reload check compares with ([`Db::set_running`]).
    pub fn running(&self) -> Option<&ReloadShape> {
        self.last.as_ref()
    }

    pub fn set_file(&mut self, path: &str, text: String) {
        self.files.insert(path.to_string(), text);
    }

    /// The assets the mod can name: every key with its kind.
    pub fn set_assets(&mut self, assets: Assets) {
        if assets != self.assets {
            self.assets = assets;
            self.items.clear();
            self.checks.clear();
        }
    }

    /// The platform nodes the mod's own operations use (`mod.toml`'s `[permissions]
    /// uses`), declared with the mod.
    pub fn set_uses(&mut self, uses: Vec<String>) {
        self.uses = uses;
    }

    /// The dependencies `mod.toml` marks `optional = true`, by id: their names exist
    /// only inside `if mod` [X5].
    pub fn set_optional_deps(&mut self, ids: BTreeSet<String>) {
        self.optional_deps = ids;
    }

    /// Whether the mod is a contract mod (`kind = "contract"`): it may hold only
    /// traits, enums and structs (P0448) [X2].
    pub fn set_contract(&mut self, contract: bool) {
        self.contract = contract;
    }

    /// The mod's `mod.toml` as written. A build that has it holds the mod's calls
    /// against its `[permissions] uses` (P0445), and the quick fix edits it; give its
    /// `uses` with [`Db::set_uses`] too.
    pub fn set_manifest(&mut self, manifest: Option<String>) {
        self.manifest = manifest;
    }

    pub fn set_view(&mut self, path: &str, text: String) {
        self.views.insert(path.to_string(), text);
    }

    /// A data file, by its path under `data/` (`quests/harvest.ron`): checked when
    /// it is in the folder of a kind the scripts declare [Q2].
    pub fn set_data(&mut self, path: &str, text: String) {
        self.data.insert(path.to_string(), text);
    }

    pub fn remove_data(&mut self, path: &str) {
        self.data.remove(path);
    }

    /// Every data file at once, by path under `data/`: what a build of a mod
    /// folder reads afresh each time.
    pub fn replace_data(&mut self, data: BTreeMap<String, String>) {
        self.data = data;
    }

    /// The namespace the mod declares its keys in (`mod.toml`'s `namespace`), when
    /// it is not the mod's id.
    pub fn set_namespace(&mut self, namespace: Option<String>) {
        self.namespace = namespace;
    }

    /// The namespace its `mod.toml` names, when it names one [K1].
    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    pub fn remove_file(&mut self, path: &str) {
        self.files.remove(path);
        self.views.remove(path);
    }

    /// A script, or a data file by its path in the mod (`data/quests/harvest.ron`).
    pub fn file(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str).or_else(|| {
            path.strip_prefix("data/")
                .and_then(|p| self.data.get(p))
                .map(String::as_str)
        })
    }

    pub fn view(&self, path: &str) -> Option<&str> {
        self.views.get(path).map(String::as_str)
    }

    fn parse(&mut self, text: &str, stats: &mut Stats) -> Arc<Parse> {
        let key = key(text);
        if let Some(p) = self.parses.get(key, self.builds) {
            return p;
        }
        stats.parsed += 1;
        let p = Arc::new(parse_file(text));
        self.parses.insert(key, Arc::clone(&p), self.builds);
        p
    }

    fn file_items(
        &mut self,
        path: &str,
        text: &str,
        parse: &Parse,
        conserved: &[String],
        prelude: &HostPrelude,
        types: Key,
    ) -> Arc<FileItems> {
        let key = key(&(path, text, conserved, types));
        if let Some(i) = self.items.get(key, self.builds) {
            return i;
        }
        let backend = Arc::clone(&self.backend);
        let i = Arc::new(file_items(
            path,
            &parse.tree,
            &ItemCx {
                prelude,
                assets: &self.assets,
                src: text,
                conserved,
                file: path,
                dialect: backend.dialect(),
            },
        ));
        self.items.insert(key, Arc::clone(&i), self.builds);
        i
    }

    /// Check and build the mod `mod_id`. `ledger` holds the persist versions so far.
    pub fn build(&mut self, mod_id: &str, ledger: &ShapeLedger) -> Build {
        let mut b = self.build_all(mod_id, ledger);
        said_once(&mut b.diagnostics);
        b
    }

    fn build_all(&mut self, mod_id: &str, ledger: &ShapeLedger) -> Build {
        let ledger_before = ledger;
        self.builds += 1;
        let build_no = self.builds;
        let mut stats = Stats::default();
        let mut diagnostics = Vec::new();
        let paths: Vec<String> = self.files.keys().cloned().collect();
        let mut parsed = Vec::new();
        let mut units: Vec<UnitSig> = Vec::new();
        let mut editor: Vec<UnitSig> = Vec::new();
        // Every file's amount types first: each file's items see every amount.
        let mut conserved: Vec<String> = Vec::new();
        let mut parses = Vec::new();
        let mut conserved_ranges: Vec<(String, patina_syntax::TextRange, String)> = Vec::new();
        // The mod's enums, structs and traits join the prelude's: every file sees
        // them.
        let mut prelude = self.prelude.clone();
        prelude.module = mod_id.to_string();
        // The host's words, apart from the prelude the build fills in.
        let surface = self.prelude.surface.clone();
        let host = Words(&surface);
        prelude.views = self
            .assets
            .iter()
            .filter(|(_, kind)| *kind == "screen_subject")
            .filter_map(|(k, _)| k.rsplit_once('#'))
            .map(|(key, about)| (key.to_string(), about.to_string()))
            .collect();
        prelude.deps = self.interfaces.keys().cloned().collect();
        // The dependencies that ship no interface: a use of one's names is P0233.
        prelude.no_interface = self
            .interfaces
            .values()
            .filter_map(|i| Some((i.module.clone(), i.missing.clone()?)))
            .collect();
        prelude.optional = self.optional_deps.clone();
        prelude.other_toolchain = (self.interfaces.iter())
            .filter(|(_, i)| !i.producer.is_patina())
            .map(|(m, _)| m.clone())
            .collect();
        // Where the mod and each dependency key what they declare [K1].
        prelude.key_namespaces = self
            .interfaces
            .values()
            .filter_map(|i| Some((i.module.clone(), i.namespace.clone()?)))
            .collect();
        if let Some(ns) = self.namespace.as_ref().filter(|ns| *ns != mod_id) {
            prelude
                .key_namespaces
                .insert(mod_id.to_string(), ns.clone());
        }
        for path in &paths {
            let text = self.files[path].clone();
            let parse = self.parse(&text, &mut stats);
            conserved.extend(patina_sema::items::conserved_of(&parse.tree, host));
            parses.push((path, text, parse));
        }
        // What each dependency says of itself: its surface, read as a file of
        // declarations, and nothing else of it [X1, X6].
        let surfaces: Vec<(String, String, String, Arc<Parse>)> = self
            .interfaces
            .values()
            .filter(|i| !i.text.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|i| {
                let parse = self.parse(&i.text, &mut stats);
                (i.path(), i.module, i.text, parse)
            })
            .collect();
        // One written by hand or by another toolchain may not read: said in its file, as
        // what the mod reads of it then is a guess.
        for (path, _, _, parse) in &surfaces {
            for e in &parse.errors {
                diagnostics.push(Diagnostic::syntax(e).in_file(path));
            }
        }
        // A dependency's `pub amount`s, after the mod's own: the mod's code names
        // them, mints one where its owner grants that, and hands them to the
        // owner's functions [X4; rung 13]. Each with its mod.
        // One whose name the mod or another dependency has too is held under its mod's
        // name, as a type is: two mods' `Coins` are two amounts [X1].
        let mut conserved_owners: Vec<(usize, String)> = Vec::new();
        {
            use patina_sema::prelude::TypeFile;
            let trees: Vec<TypeFile<'_>> = surfaces
                .iter()
                .map(|(path, module, _, parse)| TypeFile {
                    path,
                    tree: &parse.tree,
                    origin: Some(module),
                })
                .chain(parses.iter().map(|(p, _, parse)| TypeFile {
                    path: p.as_str(),
                    tree: &parse.tree,
                    origin: None,
                }))
                .collect();
            patina_sema::prelude::hold_types(&mut prelude, &trees);
            for (_, module, _, parse) in &surfaces {
                for a in patina_sema::items::conserved_of(&parse.tree, host) {
                    let held = prelude.type_of_mod(module, &a).to_string();
                    if !conserved.contains(&held) {
                        prelude.origins.insert(held.clone(), module.clone());
                        conserved_owners.push((conserved.len(), module.clone()));
                        conserved.push(held);
                    }
                }
            }
            // A struct's field may name a conserved amount [A6; lang-core-4].
            prelude.conserved_names = conserved.clone();
            // Each dependency's `pub` unit, and the name it is held under: one the
            // mod's own units or another dependency's also have is held qualified
            // (`beltworks.Conveyor`), and named so or through an `import` [X1].
            let mut own_names: BTreeSet<String> = BTreeSet::new();
            {
                let mut own: BTreeSet<String> = BTreeSet::new();
                for (_, _, parse) in &parses {
                    if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
                        own.extend(
                            [
                                KindClass::Attached,
                                KindClass::PerHandle,
                                KindClass::PerHandleWithState,
                            ]
                            .into_iter()
                            .flat_map(|class| host.items(sf, class))
                            .filter_map(|k| k.name())
                            .map(|n| n.text.clone()),
                        );
                        own_names.extend(
                            sf.enums()
                                .filter_map(|e| e.name())
                                .chain(sf.structs().filter_map(|x| x.name()))
                                .chain(sf.traits().filter_map(|t| t.name()))
                                .chain(sf.type_aliases().filter_map(|a| a.name()))
                                .chain(
                                    host.items(sf, KindClass::Conserved)
                                        .filter_map(|a| a.name()),
                                )
                                .map(|n| n.text.clone()),
                        );
                    }
                }
                own_names.extend(own.iter().cloned());
                let mut theirs: Vec<(String, String)> = Vec::new();
                for (_, module, _, parse) in &surfaces {
                    if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
                        // Its `pub` per-handle units too (Manifold's blocks): a type of
                        // one is named as a unit is, so one two dependencies share
                        // is P0609 written bare [X5].
                        let per_handle = host
                            .items(sf, KindClass::PerHandle)
                            .filter(|b| b.is_pub())
                            .filter_map(|b| b.name());
                        let attached = host.items(sf, KindClass::Attached);
                        for n in attached.filter_map(|c| c.name()).chain(per_handle) {
                            theirs.push((module.clone(), n.text.clone()));
                        }
                    }
                }
                for (m, n) in &theirs {
                    let shared =
                        own.contains(n) || theirs.iter().any(|(m2, n2)| n2 == n && m2 != m);
                    let held = if shared {
                        format!("{m}.{n}")
                    } else {
                        n.clone()
                    };
                    prelude.dep_units.push((m.clone(), n.clone(), held));
                }
            }
            // Each file's `import`s, checked against the dependencies' surfaces [D6, X1]: known
            // before the types are declared, as a struct's field and an alias may name one.
            let names = surface_names(host, &surfaces);
            for (path, _, parse) in &parses {
                let found =
                    patina_sema::items::imports_of(&prelude, path, &parse.tree, &names, &own_names);
                for d in found.diagnostics {
                    diagnostics.push(d.in_file(path));
                }
                prelude.imports.extend(found.imports);
            }
            for (file, d) in patina_sema::prelude::declare_types_from(&mut prelude, &trees) {
                diagnostics.push(d.in_file(&file));
            }
        }
        // What each dependency's surface lists of its units' functions: what
        // a brain file may name as `Script("mod:name")` [X4, H2].
        let dep_fns: Vec<patina_sema::interface::DepFn> = surfaces
            .iter()
            .flat_map(|(_, module, _, parse)| {
                patina_sema::interface::surface_fns(&prelude, module, &parse.tree)
            })
            .collect();
        // A kind's registry is in the mod's key namespace [Q2].
        if let Some(ns) = &self.namespace {
            for k in &mut prelude.data_kinds {
                k.registry = format!("{ns}:{}", k.name);
            }
        }
        // The files of the kinds of data the scripts declare, checked against the
        // mod's structs [Q2, Q6].
        let namespace = self.namespace.clone().unwrap_or_else(|| mod_id.to_string());
        // Each dependency's `sync(viewers)` vars, by its units' keys [A5].
        for (_, module, text, _) in &surfaces {
            for (c, v) in patina_sema::interface::viewers_vars(text) {
                let key = format!(
                    "{}:{}.{v}",
                    prelude.key_ns(module),
                    patina_sema::items::snake(&c)
                );
                prelude.dep_viewers.insert(key);
            }
        }
        // Each unit's key, in its mod's key namespace: a team kind's entry is
        // keyed like its unit [M6; rung 13].
        for (_, module, _, parse) in &surfaces {
            if let Some(sf) = patina_syntax::ast::SourceFile::cast(&parse.tree) {
                for c in host.items(sf, KindClass::Attached) {
                    if let Some(n) = c.name() {
                        let key = format!(
                            "{}:{}",
                            prelude.key_ns(module),
                            patina_sema::items::snake(&n.text)
                        );
                        let held = prelude.unit_name("", Some(module), &n.text);
                        prelude.unit_keys.insert(held, key);
                    }
                }
            }
        }
        for (_, _, parse) in &parses {
            if let Some(sf) = patina_syntax::ast::SourceFile::cast(&parse.tree) {
                for c in host.items(sf, KindClass::Attached) {
                    if let Some(n) = c.name() {
                        let key = format!("{namespace}:{}", patina_sema::items::snake(&n.text));
                        prelude.unit_keys.insert(n.text.clone(), key);
                    }
                }
            }
        }
        let data_check = patina_sema::data::check(&prelude, &self.assets, &self.data, &namespace);
        diagnostics.extend(data_check.diagnostics);
        // The words its data files write for `text` fields: the mod's catalog's
        // [data-text-keys].
        let data_texts = data_check.texts;
        // Its `Script("…")`s, checked once the units are known [Q1]. Their
        // names are what its code's `Script` values can be: a call of one picks
        // among them [the owner's decision, 2026-12-04].
        let data_scripts = data_check.scripts;
        prelude.data_scripts = data_scripts
            .iter()
            .map(|u| u.name.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // Those in a dependency's struct: the dependency calls them through the
        // engine, so the mod offers each [Q1; the owner's decision, 2026-12-05].
        prelude.scripts_offered = data_scripts
            .iter()
            .filter(|u| u.held_by.is_some())
            .map(|u| u.name.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // The types every file sees, positions aside: what a file's items read.
        let types_shape = {
            let mut sides = Sides::default();
            shape::types(&prelude, self.host_shape, &mut sides);
            sides.keys().0
        };
        for (path, text, parse) in parses {
            for e in &parse.errors {
                diagnostics.push(Diagnostic::syntax(e).in_file(path));
            }
            // A mark is an interface's: the checker works out what one says.
            for d in interface_marks::in_scripts(&parse.tree) {
                diagnostics.push(d.in_file(path));
            }
            if self.contract {
                for d in patina_sema::interface::contract_check(&parse.tree, host) {
                    diagnostics.push(d.in_file(path));
                }
            }
            let items = self.file_items(path, &text, &parse, &conserved, &prelude, types_shape);
            diagnostics.extend(
                items
                    .diagnostics
                    .iter()
                    .filter(|d| !broken_by_syntax(&text, &parse.errors, d))
                    .cloned()
                    .map(|d| d.or_file(path)),
            );
            for a in &items.conserved {
                conserved_ranges.push((a.name.clone(), a.name_range, path.clone()));
            }
            for c in &items.units {
                // A unit's name is its own. The functions of a struct or of a
                // type an `extend` adds to are held under the type's name, by as many
                // holders as there are places that add some (the struct itself, an
                // `extend` in each file): those are not declared twice.
                // A glue mod's `extend candles.Candle` is a holder for the dependency's
                // unit, whatever the mod's own are called.
                let glue = |x: &UnitSig| x.glue_for.is_some();
                if let Some(first) = units.iter().chain(&editor).find(|x| {
                    x.name == c.name && (x.is_attached() || c.is_attached()) && !glue(x) && !glue(c)
                }) {
                    diagnostics.push(
                        Diagnostic::error(
                            "P0404",
                            c.name_range,
                            format!("`{}` is declared twice", c.name),
                        )
                        .help(format!("the first is in {}", first.file))
                        .in_file(path),
                    );
                    continue;
                }
                if c.on_editor() {
                    editor.push(c.clone());
                } else {
                    units.push(c.clone());
                }
            }
            parsed.push((path.clone(), text, parse));
        }
        // A default runs in its trait's mod: the mod's own `pub` traits' defaults,
        // each a function of the trait's defaults holder, one of the mod's own units
        // of the game [stage 39].
        units.extend(patina_sema::defaults::holders(&prelude));
        // Editor code (brushes, gizmos) after every unit of the game [E1]: the
        // game's units keep the places they have in a mod without it, so its
        // frame table, and every byte of the game's code, is the same.
        units.append(&mut editor);
        // A dependency's `pub` units, as its surface declares them: their
        // `pub` functions, which the mod's code calls on another entity through the
        // host [X4; rung 13]. After the mod's own, each flagged as its mod's and
        // its functions named `<mod>::<Component>.<fn>`. They have no code here.
        let own_units = units.len();
        // The host's marks among a function's, in order: the profile declares them.
        let fn_marks: Vec<&str> = prelude.words().fn_marks().map(|m| m.0).collect();
        let host_marks = |written: &[String]| -> Vec<String> {
            written
                .iter()
                .filter(|m| fn_marks.contains(&m.as_str()))
                .cloned()
                .collect()
        };
        for (path, module, text, parse) in &surfaces {
            let items = self.file_items(path, text, parse, &conserved, &prelude, types_shape);
            // Each declaration's marks, by where its name starts.
            let marks = interface_marks::by_name(&parse.tree);
            // Its units, as the dependent holds them.
            let mut found: Vec<UnitSig> = Vec::new();
            for c in items.units.iter().filter(|c| c.is_attached() && c.public) {
                // Held under its own name, or qualified where another has it [X1].
                let held = prelude.unit_name("", Some(module), &c.name);
                // A glue mod's holder for it shares its name [crossmod-1 G].
                if units.iter().any(|x| x.name == held && x.glue_for.is_none()) {
                    continue;
                }
                if found.iter().any(|x| x.name == held) {
                    if prelude.other_toolchain.contains(module) {
                        diagnostics.push(
                            Diagnostic::error(
                                "P0404",
                                c.name_range,
                                format!("`{}` is declared twice", c.name),
                            )
                            .in_file(path),
                        );
                    }
                    continue;
                }
                let mut c = c.clone();
                c.foreign = Some(module.clone());
                // What it offers is its own mod's to declare and answer: the
                // dependent keeps only the offered traits' events, heard on it
                // through `needs` like its own `pub event`s [X3].
                c.offers.clear();
                // A function its surface marks `@waits` waits, so a call to it
                // waits with it (M3) or is refused where that isn't built (P0215).
                // Its `internal fn`s, named on its surface: a call of one is refused
                // with why (P0230).
                let attached: Vec<&str> = prelude.surface.kind_words(KindClass::Attached).collect();
                c.internal_fns = patina_sema::interface::internal_fns(text, &attached)
                    .into_iter()
                    .filter(|(comp, _)| *comp == c.name)
                    .map(|(_, f)| f)
                    .collect();
                for f in &mut c.fns {
                    // Its surface names its own mod's units bare: each `with`
                    // is the one the mod holds as that mod's [X1].
                    for w in f.params.iter_mut().flat_map(|p| p.with.iter_mut()) {
                        if let Some((.., held)) = prelude
                            .dep_units
                            .iter()
                            .find(|(m, n, _)| m == module && n == w)
                        {
                            *w = held.clone();
                        }
                    }
                    f.qualified = format!("{module}::{}", f.qualified);
                    // As its own wait (`@waits`): what `mark_waits` starts from. The
                    // host's marks, as the profile declares them.
                    let written = marks.get(&f.name_range.start).cloned().unwrap_or_default();
                    f.waits_itself = written.iter().any(|m| m == interface_marks::WAITS);
                    f.waits = f.waits_itself;
                    f.marks = host_marks(&written);
                }
                c.name = held;
                found.push(c);
            }
            // Its `pub block`s: the dependent asks a block a query found whether it
            // is one (`thing.block?.Conveyor`) [X5]. Only their names and the type
            // keys their surface names: their code and definitions stay with their
            // mod.
            for c in items
                .units
                .iter()
                .filter(|c| c.is(KindClass::PerHandle) && c.public)
            {
                let mut c = c.clone();
                c.foreign = Some(module.clone());
                c.offers.clear();
                c.fns.clear();
                c.handlers.clear();
                c.needs.clear();
                let words: Vec<&str> = prelude.surface.kind_words(KindClass::PerHandle).collect();
                let key = interface_marks::handle_key(&parse.tree, &c.name, &words);
                c.ext.for_dependent(key.as_deref());
                // Held under its own name, or qualified where another has it [X1].
                c.name = prelude.unit_name("", Some(module), &c.name);
                found.push(c);
            }
            // Its `extend` blocks' `pub` functions: called on the dependent's own
            // values, run as their mod, beside any `extend` of the same type the
            // dependent writes (a call finds its function by name) [K2c; base-lib-4].
            for c in items
                .units
                .iter()
                .filter(|c| matches!(c.holder, patina_sema::items::Holder::Extend(_)))
            {
                let mut c = c.clone();
                c.foreign = Some(module.clone());
                c.fns.retain(|f| f.public);
                if c.fns.is_empty() {
                    continue;
                }
                for f in &mut c.fns {
                    f.qualified = format!("{module}::{}", f.qualified);
                    let written = marks.get(&f.name_range.start).cloned().unwrap_or_default();
                    f.marks = host_marks(&written);
                }
                found.push(c);
            }
            // What its interface declares that its producer may not, and marks no
            // one declares [the mod-interfaces proposal, design 4].
            if let Some(iface) = self.interfaces.get(module) {
                // Another toolchain's surface is told what is wrong in it, as a mod's
                // own files are: Patina's own was checked when its mod was built.
                if !iface.producer.is_patina() {
                    diagnostics.extend(items.diagnostics.iter().cloned().map(|d| d.or_file(path)));
                }
                diagnostics.extend(patina_sema::interface::foreign::check(
                    iface,
                    &parse.tree,
                    host,
                    &prelude,
                    &items.units,
                ));
            }
            units.extend(found);
        }
        // The dependencies' surfaces come after the mod's own files.
        let own_files = parsed.len();
        for (path, _, text, parse) in surfaces {
            parsed.push((path, text, parse));
        }

        // A glue mod's `extend dep.Component: Trait`, on the dependency's unit
        // [X3; crossmod-1 G].
        for (file, d) in patina_sema::items::glue_targets(&prelude, &mut units) {
            diagnostics.push(d.in_file(&file));
        }
        // A function's parameter that takes one of the mod's units (`d: Door`)
        // [the owner's decision, 2026-12-05].
        for (file, d) in patina_sema::items::unit_params(&prelude, &mut units) {
            diagnostics.push(d.in_file(&file));
        }
        // What each unit leaves to its traits' defaults is its own function,
        // with the trait's code [X3].
        patina_sema::items::offered_defaults(&prelude, &mut units);
        for (file, d) in patina_sema::items::scope_events(&prelude, &mut units) {
            diagnostics.push(d.in_file(&file));
        }
        // What another entity's code reads of a unit's vars is a function of
        // that unit [C3].
        patina_sema::items::remote_reads(
            &parsed[..own_files]
                .iter()
                .map(|(_, _, parse)| &parse.tree)
                .collect::<Vec<_>>(),
            host,
            &mut units,
        );
        // A call made on what a run has just spawned is a function of its own,
        // started to make it when the entity exists [T1].
        patina_sema::items::held_calls(
            &parsed[..own_files]
                .iter()
                .map(|(path, _, parse)| (path.as_str(), &parse.tree))
                .collect::<Vec<_>>(),
            &prelude,
            &mut units,
        );
        // An optional dependency's names outside `if mod` [X5; crossmod-1 O].
        for (file, d) in patina_sema::interface::optional_uses(
            &prelude,
            &units,
            &parsed[..own_files]
                .iter()
                .map(|(path, _, parse)| (path.as_str(), &parse.tree))
                .collect::<Vec<_>>(),
        ) {
            diagnostics.push(d.in_file(&file));
        }
        // What a dependency marks `deprecated("…")`, named in the mod's own files
        // [X6; crossmod-1 I].
        for (file, d) in patina_sema::interface::deprecated_uses(
            &prelude,
            &units,
            &parsed[..own_files]
                .iter()
                .map(|(path, _, parse)| (path.as_str(), &parse.tree))
                .collect::<Vec<_>>(),
        ) {
            diagnostics.push(d.in_file(&file));
        }
        // What only the whole mod can say: each struct and unit has what its
        // traits promise [X3], and no two declarations make one engine key.
        for (file, d) in patina_sema::items::check_mod(
            &prelude,
            &units,
            &conserved_ranges,
            self.backend.dialect(),
            &parsed[..own_files]
                .iter()
                .map(|(path, text, parse)| (path.as_str(), text.as_str(), &parse.tree))
                .collect::<Vec<_>>(),
        ) {
            diagnostics.push(d.in_file(&file));
        }
        // The host's rules over the whole mod's signatures (Manifold's editor code,
        // whose gizmos find their units [E1 to E5], and its brain files checked
        // against the units both ways [H2]).
        let backend = Arc::clone(&self.backend);
        let dialect = backend.dialect();
        dialect.mod_signatures(
            &mut ModSigs::new(
                &prelude,
                &self.assets,
                &mut units,
                &dep_fns,
                &mut self.dialect_memory,
            ),
            &mut diagnostics,
        );
        // Bodies: checked per handler and function, reused when neither the body nor
        // the mod's signatures changed.
        // Which settings point at a placed thing carrying one of the mod's
        // units [M1].
        patina_sema::items::placed_things(&prelude, &mut units);
        // What each handler of one of the mod's events is given [T7].
        for (file, d) in patina_sema::items::event_values(&prelude, &mut units) {
            diagnostics.push(d.in_file(&file));
        }
        // Which functions wait: theirs and their callers' [M3], through a handle
        // too, which the signatures alone can't say: a function that calls one is
        // checked here to learn whose function it calls ([`patina_sema::waits`]).
        // Its check is checked again below with every function's waits known.
        patina_sema::waits::settle(&mut units, |units, ci, fi| {
            let file = |path: &str| {
                let (_, _, parse) = parsed.iter().find(|(p, ..)| p == path)?;
                ast::SourceFile::cast(&parse.tree)
            };
            let syntax = patina_sema::runs::fn_syntax(&units[ci], fi, &prelude, file)?;
            let cx = CheckCx {
                units,
                prelude: &prelude,
                assets: &self.assets,
                conserved: &conserved,
                dialect: self.backend.dialect(),
            };
            Some(check_body(cx, ci, syntax).body)
        });
        patina_sema::items::waiting_timers(&mut units);
        // A trait's function can't [X3].
        for (file, d) in patina_sema::items::trait_waits(&prelude, &units) {
            diagnostics.push(d.in_file(&file));
        }

        // Persist versions: each part's saved shape (O5), its fields by name and
        // type and by declared kind. A shape no release had is a draft of the next
        // version (D09). An upgrade reads what earlier releases saved, typed by the
        // newest of them that had each var. `ledger` is what a publish of this build
        // records.
        let mut ledger = ledger.clone();
        let mut versions = BTreeMap::new();
        let mut drafts: Vec<String> = Vec::new();
        // Each part's declared kinds, a field each, by local id.
        let mut part_kinds: BTreeMap<String, Vec<String>> = BTreeMap::new();
        // Each unit's older vars an upgrade reads, and those it can't (a list, a
        // map, an optional, a handle: by the type the release saved them with).
        let mut olds: Vec<OldVars> = Vec::new();
        // The enums an upgrade reads as a release saved them, where their cases have
        // changed since: each a type of its own, after the prelude's [O5; versioning-2].
        let mut saved_enums: Vec<(String, Vec<String>)> = Vec::new();
        {
            let names = CheckCx {
                units: &units,
                prelude: &prelude,
                assets: &self.assets,
                conserved: &conserved,
                dialect,
            };
            for c in &units {
                let mut fields: Vec<(String, patina_sema::Ty)> = Vec::new();
                let mut unread: Vec<(String, String)> = Vec::new();
                // The parts of its state the host saves: a holder's, an item's too
                // (Manifold's), so a changed var set between releases is a draft
                // [items-1, I-E8].
                for part in self.backend.saved_parts(c) {
                    // A dependency's settings part (on its surface since
                    // ladder-on-base C2) is its mod's alone: this mod neither versions,
                    // drafts nor records it in its ledger, as no build before C2 saw it.
                    if c.foreign.is_some() && part.settings {
                        continue;
                    }
                    let shape: Vec<String> = part
                        .members
                        .iter()
                        .map(|&i| {
                            let (name, ty) = part.member(c, i);
                            format!("{name}:{}", crate::reload::shape_ty(ty, &names))
                        })
                        .collect();
                    // What the host is told of the part: the kinds it declares its
                    // fields with.
                    let declared = self.backend.part_kinds(c, &part, &prelude);
                    let kinds = patina_backend::ledger::kinds_column(&declared.kinds);
                    part_kinds.insert(part.local_id.clone(), declared.kinds);
                    // A struct renamed with `was` is the struct a row names by an old
                    // name: the rename changes no version [Q7].
                    let renamed = &prelude.struct_were;
                    let v = match ledger_before.version_as(
                        &part.local_id,
                        &shape.join(","),
                        &kinds,
                        renamed,
                    ) {
                        Ok(p) => {
                            if p.draft {
                                drafts.push(part.local_id.clone());
                            }
                            // It is the version the lookup gave.
                            let _ =
                                ledger.record_as(&part.local_id, &shape.join(","), &kinds, renamed);
                            p.version
                        }
                        Err(why) => {
                            diagnostics.push(
                                Diagnostic::error("P0973", c.name_range, why).in_file(&c.file),
                            );
                            u16::MAX
                        }
                    };
                    versions.insert(part.local_id.clone(), v);
                    if part.settings {
                        continue;
                    }
                    for (pv, old) in ledger_before
                        .rows(&part.local_id)
                        .iter()
                        .rev()
                        .filter(|(pv, _)| *pv < v)
                    {
                        let kinds = ledger_before.kinds_of(&part.local_id, *pv);
                        for (k, field) in old.split(',').filter(|f| !f.is_empty()).enumerate() {
                            let Some((n, t)) = field.split_once(':') else {
                                continue;
                            };
                            if fields.iter().any(|(f, _)| f == n)
                                || unread.iter().any(|(f, _)| f == n)
                            {
                                continue;
                            }
                            if let Some(t) = ledger_type(t) {
                                fields.push((n.to_string(), t));
                            } else if let Some(e) = prelude.enums.iter().position(|e| e.name == t) {
                                // An enum, by the cases the release saved (its declared
                                // kind); a row from before kinds were recorded, as it is.
                                let cases = kinds
                                    .and_then(|ks| ks.split(';').nth(k))
                                    .and_then(saved_cases);
                                let ty = match cases {
                                    Some(cases) if cases != prelude.enums[e].cases => {
                                        let name = format!("{t}{}", patina_sema::prelude::AS_SAVED);
                                        let at = match saved_enums
                                            .iter()
                                            .position(|(n, c)| *n == name && *c == cases)
                                        {
                                            Some(i) => i,
                                            None => {
                                                saved_enums.push((name, cases));
                                                saved_enums.len() - 1
                                            }
                                        };
                                        patina_sema::Ty::Enum((prelude.enums.len() + at) as u16)
                                    }
                                    _ => patina_sema::Ty::Enum(e as u16),
                                };
                                fields.push((n.to_string(), ty));
                            } else {
                                unread.push((n.to_string(), t.to_string()));
                            }
                        }
                    }
                }
                fields.sort_by(|a, b| a.0.cmp(&b.0));
                unread.sort();
                olds.push((fields, unread));
            }
        }
        for (name, cases) in saved_enums {
            prelude.enums.push(patina_sema::prelude::EnumSig {
                name,
                cases,
                public: false,
            });
        }
        for (c, (fields, unread)) in units.iter_mut().zip(olds) {
            if let Some(u) = &mut c.upgrade {
                u.old_fields = fields;
                u.old_unread = unread;
            }
        }
        // Everything a body's check reads besides its own text: what the mod
        // declares, and where (`shape`).
        let (mod_shape, mod_places) = {
            let mut sides = Sides::default();
            shape::types(&prelude, self.host_shape, &mut sides);
            shape::units(&units, &mut sides);
            let (what, places) = sides.keys();
            (key(&(what, &conserved)), places)
        };
        let mut bodies: Vec<(usize, BodyRef, TypedBody, String)> = Vec::new();
        // What the database's own check found (`set_verify`).
        let mut stale: Vec<Diagnostic> = Vec::new();
        // What the defaults holders' code says, said unless the trait's default says it.
        let mut held: Vec<Diagnostic> = Vec::new();
        for (ci, comp) in units.iter().enumerate() {
            // A dependency's: its code is its own mod's.
            if comp.foreign.is_some() {
                continue;
            }
            let Some((_, text, parse)) = parsed.iter().find(|(p, ..)| *p == comp.file) else {
                continue;
            };
            let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
                continue;
            };
            let Some(members) = patina_sema::runs::members_of(sf, &prelude, comp) else {
                continue;
            };
            // Each body with the file its code is in: the unit's own, but for
            // a trait's default, whose code is where the trait is declared.
            let mut todo: Vec<(
                BodyRef,
                BodySyntax<'_>,
                patina_syntax::TextRange,
                String,
                &str,
                &str,
            )> = Vec::new();
            for (hi, h) in comp.handlers.iter().enumerate() {
                // A handler whose code waits: its body is checked as the function it
                // starts, and the handler only starts it [M2]. A timer's code is
                // a function too.
                let waits = comp
                    .fns
                    .iter()
                    .position(|f| f.of_handler == Some(hi) && (f.waits || f.timer.is_some()));
                if let (Some(fi), Some(ast::Member::Handler(hs))) =
                    (waits, members.get(h.member_index).copied())
                {
                    todo.push((
                        BodyRef::Fn(fi),
                        BodySyntax::HandlerFn(fi, hs),
                        hs.range(),
                        comp.fns[fi].qualified.clone(),
                        comp.file.as_str(),
                        text.as_str(),
                    ));
                    // A timer's code [T5] is run by the engine's timer for it:
                    // nothing starts it. Code that waits is a task the run starts,
                    // checked as a function of its own.
                    if comp.fns[fi].timer.is_some() {
                        let body = patina_sema::items::timer_body_name(&h.qualified);
                        if let Some(bi) = comp.fns.iter().position(|f| f.qualified == body) {
                            todo.push((
                                BodyRef::Fn(bi),
                                BodySyntax::HandlerFn(bi, hs),
                                hs.range(),
                                body,
                                comp.file.as_str(),
                                text.as_str(),
                            ));
                        }
                        continue;
                    }
                    bodies.push((
                        ci,
                        BodyRef::Handler(hi),
                        starter(ci, comp, hi, fi, hs),
                        comp.file.clone(),
                    ));
                    continue;
                }
                if let Some(ast::Member::Handler(hs)) = members.get(h.member_index).copied() {
                    todo.push((
                        BodyRef::Handler(hi),
                        BodySyntax::Handler(hi, hs),
                        hs.range(),
                        h.qualified.clone(),
                        comp.file.as_str(),
                        text.as_str(),
                    ));
                }
            }
            for (fi, f) in comp.fns.iter().enumerate() {
                if let Some(call) = &f.held {
                    if let Some(body) =
                        patina_sema::made::held(ci, comp, fi, call, &units, &prelude)
                    {
                        bodies.push((ci, BodyRef::Fn(fi), body, comp.file.clone()));
                    }
                    continue;
                }
                if let Some(got) = f.getter {
                    bodies.push((
                        ci,
                        BodyRef::Fn(fi),
                        patina_sema::made::getter(ci, comp, fi, got),
                        comp.file.clone(),
                    ));
                    continue;
                }
                // A forward: its call, through the host, to the trait's mod [stage 39].
                if f.default_of.as_ref().is_some_and(|d| d.in_its_mod) {
                    if let Some(body) = patina_sema::defaults::forward(ci, comp, fi, &prelude) {
                        bodies.push((ci, BodyRef::Fn(fi), body, comp.file.clone()));
                    }
                    continue;
                }
                if let Some(d) = &f.default_of {
                    // The trait's own function, in the file that declares it.
                    let found = parsed.iter().find(|(p, ..)| *p == d.file).and_then(
                        |(path, text, parse)| {
                            let fs = ast::SourceFile::cast(&parse.tree)?
                                .traits()
                                .find(|t| t.name().is_some_and(|n| n.text == d.trait_name))?
                                .fns()
                                .find(|x| x.name().is_some_and(|n| n.text == d.function))?;
                            Some((fs, path.as_str(), text.as_str()))
                        },
                    );
                    if let Some((fs, path, text)) = found {
                        todo.push((
                            BodyRef::Fn(fi),
                            BodySyntax::Fn(fi, fs),
                            fs.range(),
                            f.qualified.clone(),
                            path,
                            text,
                        ));
                    }
                    continue;
                }
                if let Some(ast::Member::Fn(fs)) = members.get(f.member_index).copied() {
                    todo.push((
                        BodyRef::Fn(fi),
                        BodySyntax::Fn(fi, fs),
                        fs.range(),
                        f.qualified.clone(),
                        comp.file.as_str(),
                        text.as_str(),
                    ));
                }
            }
            if let Some(u) = &comp.upgrade
                && let Some(ast::Member::Upgrade(us)) = members.get(u.member_index).copied()
            {
                todo.push((
                    BodyRef::Upgrade,
                    BodySyntax::Upgrade(us),
                    us.range(),
                    format!("{}.upgrade", comp.name),
                    comp.file.as_str(),
                    text.as_str(),
                ));
            }
            for (which, syntax, range, qualified, file, text) in todo {
                let start = range.start;
                let body_text = &text[range.start as usize..range.end as usize];
                let key = key(&(mod_shape, ci, &qualified, body_text, file));
                // Where everything is declared and where this body starts: what a
                // check that kept a position outside its own text is good for.
                let places = shape::key(&(mod_places, start));
                let check = || {
                    let mut checked = check_body(
                        CheckCx {
                            units: &units,
                            prelude: &prelude,
                            assets: &self.assets,
                            conserved: &conserved,
                            dialect,
                        },
                        ci,
                        syntax,
                    );
                    // A wait stands on a line of its own [M2].
                    if let Some(r) = patina_ir::suspend::misplaced_site(&checked.body.stmts) {
                        checked.diagnostics.push(
                            Diagnostic::error(
                                "P0811",
                                r,
                                "this waits in the middle of an expression",
                            )
                            .help("put the wait on a line of its own, or keep its value with `let x = …`"),
                        );
                    }
                    let diagnostics: Vec<(Diagnostic, bool)> = checked
                        .diagnostics
                        .into_iter()
                        .map(|d| match points_outside(&d, range) {
                            true => (d, false),
                            false => match d.shifted(-i64::from(start)) {
                                Some(d) => (d, true),
                                None => (moved_out(&qualified, start), false),
                            },
                        })
                        .collect();
                    let outside = diagnostics.iter().any(|(_, moves)| !moves);
                    CheckedBody {
                        body: checked.body.shifted(-i64::from(start)),
                        diagnostics,
                        places: outside.then_some(places),
                    }
                };
                let reused = self
                    .checks
                    .get(key, build_no)
                    .filter(|c| c.places.is_none_or(|p| p == places));
                let cached = match reused {
                    Some(c) => {
                        stats.checks_reused += 1;
                        if self.verify && check() != *c {
                            stale.push(
                                Diagnostic::error(
                                    "P0991",
                                    patina_syntax::TextRange::new(start, start),
                                    format!(
                                        "the compiler reused a check of `{qualified}` that no longer holds (a compiler bug)"
                                    ),
                                )
                                .in_file(file),
                            );
                        }
                        c
                    }
                    None => {
                        stats.checked += 1;
                        let c = Arc::new(check());
                        self.checks.insert(key, Arc::clone(&c), build_no);
                        c
                    }
                };
                let said = cached.diagnostics.iter().cloned().map(|(d, moves)| {
                    let d = match moves {
                        true => d
                            .shifted(i64::from(start))
                            .unwrap_or_else(|| moved_out(&qualified, start)),
                        false => d,
                    };
                    d.in_file(file)
                });
                // A defaults holder's code is its trait's: what is wrong with it is
                // said where the trait's default is checked, so the holder's own
                // words wait to be weighed against those [stage 39].
                match patina_sema::defaults::is_holder(&units[ci]) {
                    true => held.extend(said),
                    false => diagnostics.extend(said),
                }
                bodies.push((
                    ci,
                    which,
                    cached.body.shifted(i64::from(start)),
                    file.to_string(),
                ));
            }
        }
        diagnostics.append(&mut stale);
        diagnostics.extend(unsaid(held, &diagnostics));
        // A unit's forward is the mod's own code's way to its trait's default: one
        // nothing of the mod calls, nor another mod by name, costs a call through the
        // trait for nothing, so it isn't built [stage 39]. A struct's stays: the mod's
        // data offer answers a call on its value with it.
        let called: std::collections::BTreeSet<(usize, usize)> = bodies
            .iter()
            .flat_map(|(_, _, body, _)| patina_sema::waits::calls_in(body))
            .collect();
        bodies.retain(|(ci, which, ..)| match which {
            BodyRef::Fn(fi) => {
                let f = &units[*ci].fns[*fi];
                let forward = f.default_of.as_ref().is_some_and(|d| d.in_its_mod)
                    && matches!(units[*ci].holder, patina_sema::items::Holder::Kind(_));
                !forward || f.public || called.contains(&(*ci, *fi))
            }
            _ => true,
        });
        // A trait's defaults that nothing of the mod offers yet: checked as an
        // offering unit's are, and never built [X3].
        for holder in patina_sema::items::unoffered_trait_holders(&prelude, &units) {
            let mut all = units.clone();
            all.push(holder);
            let hi = all.len() - 1;
            let h = &all[hi];
            for (fi, f) in h.fns.iter().enumerate() {
                let Some(d) = &f.default_of else { continue };
                let Some(fs) =
                    parsed
                        .iter()
                        .find(|(p, ..)| *p == d.file)
                        .and_then(|(_, _, parse)| {
                            ast::SourceFile::cast(&parse.tree)?
                                .traits()
                                .find(|t| t.name().is_some_and(|n| n.text == d.trait_name))?
                                .fns()
                                .find(|x| x.name().is_some_and(|n| n.text == d.function))
                        })
                else {
                    continue;
                };
                // A default already refused for what it reads (P0435) is said once.
                let span = fs.syntax().range;
                if diagnostics.iter().any(|x| {
                    x.is_error()
                        && x.file == d.file
                        && span.start <= x.range.start
                        && x.range.end <= span.end
                }) {
                    continue;
                }
                let checked = check_body(
                    CheckCx {
                        units: &all,
                        prelude: &prelude,
                        assets: &self.assets,
                        conserved: &conserved,
                        dialect,
                    },
                    hi,
                    BodySyntax::Fn(fi, fs),
                );
                diagnostics.extend(checked.diagnostics.into_iter().map(|d| d.in_file(&h.file)));
            }
        }
        // The bodies the host's rules make of the checked ones (Manifold's getters
        // for what a brain names as a target [H2], and the world check a block
        // timer's code opens with [B4]), lowered with the others.
        let made = {
            let seen: Vec<(usize, BodyRef, &TypedBody)> = bodies
                .iter()
                .map(|(ci, which, body, _)| (*ci, *which, body))
                .collect();
            dialect.made_bodies(&MadeIn {
                prelude: &prelude,
                units: &units,
                bodies: &seen,
            })
        };
        for (ci, which, body) in made {
            let file = units[ci].file.clone();
            bodies.push((ci, which, body, file));
        }
        // A dependency's function that waits, started or raced: a function of the
        // caller's unit that makes the call and waits with it [lists-seams S4,
        // S5].
        let made = {
            let mut refs: Vec<&mut TypedBody> = bodies.iter_mut().map(|(_, _, b, _)| b).collect();
            patina_sema::remote_starts::add(&mut units, &mut refs)
        };
        for (ci, fi, body) in made {
            let file = units[ci].file.clone();
            bodies.push((ci, BodyRef::Fn(fi), body, file));
        }
        // Another mod's call of a function that waits: the task that answers it,
        // started and ended by functions the compiler makes [X4, M3; crossmod-1 W].
        let checked: Vec<(usize, usize, TypedBody)> = bodies
            .iter()
            .filter_map(|(ci, which, body, _)| match which {
                BodyRef::Fn(fi) => Some((*ci, *fi, body.clone())),
                _ => None,
            })
            .collect();
        // And a call the mod's own code makes, waiting, on another entity's
        // function of the mod's own: the same task, started in the module [M3;
        // patina-1.0.md 166].
        let mut waited: std::collections::BTreeSet<(usize, usize)> = Default::default();
        for (_, _, body, _) in &bodies {
            patina_sema::thir::walk(&body.stmts, &mut |node| {
                if let patina_sema::thir::Node::Expr(patina_sema::thir::Expr {
                    kind:
                        patina_sema::thir::ExprKind::RemoteCall {
                            unit,
                            func,
                            waits: Some(_),
                            ..
                        },
                    ..
                }) = node
                    && units[*unit as usize].foreign.is_none()
                {
                    waited.insert((*unit as usize, *func));
                }
                true
            });
        }
        for (ci, fi, body) in patina_sema::waiting::add(
            &mut units,
            &|ci, fi| {
                checked
                    .iter()
                    .find(|(c, f, _)| *c == ci && *f == fi)
                    .map(|(_, _, b)| b.clone())
            },
            &|ci, fi| waited.contains(&(ci, fi)),
        ) {
            let file = units[ci].file.clone();
            bodies.push((ci, BodyRef::Fn(fi), body, file));
        }
        // Predicted code: what it may do outside `server { }`, and where it makes the
        // effects the engine compares [P2, P3].
        let texts: BTreeMap<String, String> = parsed
            .iter()
            .map(|(p, t, _)| (p.clone(), t.clone()))
            .collect();
        // What each body touches: the backend loads and writes back by it, and the
        // declarations say it.
        let access: BTreeMap<(usize, BodyRef), patina_sema::access::Access> = {
            let ins: Vec<patina_sema::access::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, which, body, _)| patina_sema::access::BodyIn {
                    unit: *ci,
                    func: match which {
                        BodyRef::Fn(f) => Some(*f),
                        _ => None,
                    },
                    body,
                })
                .collect();
            let all = patina_sema::access::summaries(&ins, &units);
            bodies
                .iter()
                .zip(all)
                .map(|((ci, which, ..), a)| ((*ci, *which), a))
                .collect()
        };
        // What each function does, closed over its calls: which compute only [H3].
        // A call on another entity is what its callee does: the mod's own by its
        // body, another mod's by its surface, when the engine runs it in `read` mode
        // [creatures-1 item 9, E3].
        let purity_in: Vec<patina_sema::purity::BodyIn<'_>> = bodies
            .iter()
            .filter_map(|(ci, which, body, file)| match which {
                BodyRef::Fn(fi) => Some(patina_sema::purity::BodyIn {
                    unit: *ci,
                    func: *fi,
                    body,
                    file,
                }),
                _ => None,
            })
            .collect();
        let remote = patina_sema::purity::Remote {
            deps: &dep_fns,
            in_read: self.backend.calls_in_read(),
        };
        let purity = patina_sema::purity::Purity::of(&units, &prelude, &purity_in, remote);
        self.effects = patina_sema::effects::lines(&units, &prelude, &purity_in, remote);
        // The host's rules over every body of the mod (Manifold's predicted, client
        // and editor code, request values and brain hooks [P2, P3, P6, E1 to E5, A7,
        // H3, H4], and the scripts its data files name [Q1]).
        let host = {
            let ins: Vec<patina_sema::dialect::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, which, body, file)| patina_sema::dialect::BodyIn {
                    unit: *ci,
                    which: *which,
                    body,
                    file,
                })
                .collect();
            let mut out = ModOutputs::default();
            dialect.mod_bodies(
                &ModBodies {
                    mod_id,
                    prelude: &prelude,
                    units: &units,
                    bodies: &ins,
                    texts: &texts,
                    deps: &dep_fns,
                    scripts: &data_scripts,
                    manifest: self.manifest.as_deref(),
                    uses: &self.uses,
                    conserved: &conserved,
                    conserved_owners: &conserved_owners,
                },
                &Summaries {
                    access: &access,
                    purity: &purity,
                },
                &mut out,
            );
            out
        };
        diagnostics.extend(host.diagnostics);
        // A struct's functions compute only, and so does what a trait's function
        // that doesn't act promises [H3; rung 13].
        diagnostics.extend(patina_sema::purity::check_structs(
            &purity, &units, &prelude, &texts,
        ));
        // A `while` that waits, whose condition nothing can change (P0825).
        {
            let ins: Vec<patina_sema::endless::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, _, body, file)| patina_sema::endless::BodyIn {
                    unit: *ci,
                    body,
                    file,
                })
                .collect();
            diagnostics.extend(patina_sema::endless::check(&units, &ins));
        }
        // A call onto another carrier that starts a task or emits, on a host that
        // runs it inside the caller's run (P0984).
        diagnostics.extend(patina_sema::purity::check_carrier_calls(
            &purity, &units, &prelude, &texts,
        ));
        let handler_effects = host.effects;
        let fn_marks: BTreeMap<String, Vec<String>> = host
            .marks
            .iter()
            .map(|(&(ci, fi), m)| (units[ci].fns[fi].qualified.clone(), m.clone()))
            .collect();
        self.marks = host
            .marks
            .iter()
            .map(|(&(ci, fi), m)| {
                (
                    (units[ci].name.clone(), units[ci].fns[fi].name.clone()),
                    m.clone(),
                )
            })
            .collect();
        if self.check_only {
            let named = |(path, text, parse): &(String, String, Arc<Parse>)| {
                patina_sema::interface::named_by_mod(&prelude, path, text, &parse.tree)
                    .map(|named| (path.clone(), named))
            };
            self.named_by_mod = parsed.iter().filter_map(named).collect();
        }
        self.waiting = units
            .iter()
            .filter(|c| c.foreign.is_none())
            .flat_map(|c| {
                c.fns
                    .iter()
                    .filter(|f| f.public && f.waits)
                    .map(|f| (c.name.clone(), f.name.clone()))
            })
            .collect();
        self.computes_only = purity
            .computes_only()
            .iter()
            .map(|(ci, fi)| (units[*ci].name.clone(), units[*ci].fns[*fi].name.clone()))
            .collect();
        // In each file, in source order.
        diagnostics.sort_by(|a, b| {
            (a.file.as_str(), a.range.start).cmp(&(b.file.as_str(), b.range.start))
        });

        // The host's check of the mod's screen files: Manifold's screens bind only
        // real, synced state, both ways [C5].
        diagnostics.extend(self.backend.check_views(
            &ViewsIn {
                key_ns: prelude.key_ns(mod_id),
                units: &units,
                scripts: &self.files,
                views: &self.views,
            },
            &mut self.host_memory,
        ));

        // What the host's rules say after its check of the other files: Manifold's
        // platform permissions the mod's calls need, against what its `mod.toml` asks
        // for in `uses` [FL C09], and a dependency's amount minted without its
        // owner's grant [E7; rung 13].
        diagnostics.extend(host.after_files);

        if self.check_only || diagnostics.iter().any(Diagnostic::is_error) {
            self.sweep(build_no);
            if self.check_only && self.keep_analysis {
                self.analysis = Some(Arc::new(Analysis {
                    backend: Arc::clone(&self.backend),
                    mod_id: mod_id.to_string(),
                    files: parsed,
                    own_files,
                    units,
                    prelude,
                    assets: self.assets.clone(),
                    conserved,
                    bodies,
                    views: self
                        .views
                        .iter()
                        .map(|(p, t)| (p.clone(), t.clone()))
                        .collect(),
                    archetypes: self
                        .data
                        .iter()
                        .filter(|(p, _)| p.starts_with("archetypes/") && p.ends_with(".ron"))
                        .map(|(p, t)| (format!("data/{p}"), t.clone()))
                        .collect(),
                    scripts: data_scripts,
                }));
            }
            return Build {
                diagnostics,
                linked: None,
                stats,
                ledger,
                drafts,
            };
        }

        // What each `upgrade` reads of its old fields: one that reads an enum is
        // declared to read the engine's `Variant`. An old enum var it doesn't read is
        // left out of what it is handed, so an upgrade that reads none is built as
        // before [O5; versioning-2].
        for (ci, which, body, _) in &bodies {
            if !matches!(which, BodyRef::Upgrade) {
                continue;
            }
            let mut reads: Vec<String> = Vec::new();
            patina_sema::thir::walk(&body.stmts, &mut |node| {
                if let patina_sema::thir::Node::Expr(e) = node
                    && let patina_sema::thir::ExprKind::OldField(name) = &e.kind
                    && !reads.contains(name)
                {
                    reads.push(name.clone());
                }
                true
            });
            if let Some(u) = units.get_mut(*ci).and_then(|c| c.upgrade.as_mut()) {
                u.old_fields
                    .retain(|(n, t)| !matches!(t, patina_sema::Ty::Enum(_)) || reads.contains(n));
                u.reads = reads;
            }
        }

        // From here on the units are the mod's own: a dependency's go to the
        // backend apart, as what the mod calls through the host [X4; rung 13].
        let foreign = units.split_off(own_units);

        // Lowering, per body, reused when the body and its place are the same.
        let files: Vec<SourceFile> = parsed
            .iter()
            .enumerate()
            .map(|(i, (path, text, _))| SourceFile {
                path: path.clone(),
                sha256: sha256(text.as_bytes()),
                // A dependency's surface is not the mod's own code.
                library: i >= own_files,
            })
            .collect();
        let mut lowered = Vec::new();
        // The functions that wait, by their ids, for [`function_clash`].
        let mut waiting: BTreeMap<u32, String> = BTreeMap::new();
        // The names lowering spells types with: part of what a lowered body is.
        let mut names = patina_ir::lower::Names::of(&prelude, &units, &conserved);
        // And the dependencies' units after the mod's own, as the checker numbers
        // them: a search for one names it [ladder-on-base C3].
        names.units.extend(foreign.iter().map(|c| c.name.clone()));
        // A mod's things are wide when it can need a block's lasting form: a
        // waiting function keeps one across its `wait`, or one of its own blocks
        // offers a trait it searches, which it must call directly with the cell
        // [X3, E7]. Everywhere else a thing is as narrow as it was.
        {
            use patina_sema::thir::{ExprKind, Node, QueryOf};
            // A thing, or a value holding one: in a list, a map's value or a struct's
            // field [C19; lang-core-2, lang-core-4].
            fn thing(t: patina_sema::Ty) -> bool {
                match t {
                    patina_sema::Ty::Thing(_) => true,
                    patina_sema::Ty::Opt(i) | patina_sema::Ty::List(i) => thing(*i),
                    patina_sema::Ty::Map(kv) => thing(kv.1),
                    patina_sema::Ty::Struct(s) => s.fields.iter().any(|(_, f)| thing(*f)),
                    _ => false,
                }
            }
            // A thing in a list kept across a wait, or in a unit's var, is
            // kept past the tick too [C19; lang-core-2].
            let kept = bodies.iter().any(|(ci, which, body, _)| {
                matches!(which, BodyRef::Fn(fi) if units[*ci].fns[*fi].waits)
                    && body.locals.iter().any(|l| thing(l.ty))
            }) || units.iter().any(|c| c.vars.iter().any(|v| thing(v.ty)));
            let mut searched: std::collections::BTreeSet<u16> = Default::default();
            for (_, _, body, _) in &bodies {
                patina_sema::thir::walk(&body.stmts, &mut |n| {
                    if let Node::Expr(e) = n
                        && let ExprKind::Query {
                            of: QueryOf::Trait(t),
                            ..
                        } = &e.kind
                    {
                        searched.insert(*t);
                    }
                    true
                });
            }
            let own_offers_searched = units.iter().any(|c| {
                c.is(KindClass::PerHandle) && c.offers.iter().any(|(t, _)| searched.contains(t))
            });
            // A thing asked the per-handle unit it is (`thing.block`) needs its
            // cell [X5].
            let mut handles_asked = false;
            for (_, _, body, _) in &bodies {
                patina_sema::thir::walk(&body.stmts, &mut |n| {
                    if let Node::Expr(e) = n
                        && let ExprKind::ThingHandle(_) = &e.kind
                    {
                        handles_asked = true;
                    }
                    true
                });
            }
            names.wide_things = kept || own_offers_searched || handles_asked;
        }
        // The callees whose guard reads a caller's frame table, so a call on
        // another entity passes it them.
        names.framed_guards = access
            .iter()
            .filter(|(_, a)| a.guard_reads_frames())
            .filter_map(|((ci, which), _)| match which {
                BodyRef::Fn(fi) => Some(units[*ci].fns[*fi].qualified.clone()),
                _ => None,
            })
            .collect();
        // What lowering spells the host's things with: Manifold's asset settings
        // kept as ids, where each unit's state is watched from, and text for
        // each reader.
        self.backend.fill_names(
            &mut names,
            &NamesIn {
                mod_id,
                key_ns: prelude.key_ns(mod_id),
                units: &units,
            },
        );
        // Code that waits for an event: a race that resolves drops the events its
        // calls paused on [I4c]. Without one, every body is as it was.
        names.event_waits = bodies
            .iter()
            .any(|(_, _, body, _)| patina_sema::thir::waits_for_event(&body.stmts));
        // A mod's own generic functions: a copy for each struct type its calls give
        // one, and the function itself left out when nothing calls it as itself
        // [X3; generics per type]. A mod with none has none.
        let (copies, left_out) = if diagnostics.iter().any(Diagnostic::is_error) {
            (Vec::new(), Vec::new())
        } else {
            copies_of(&units, &prelude, &bodies)
        };
        // Each file's line starts, found once.
        let line_starts: Vec<Vec<u32>> = parsed
            .iter()
            .map(|(_, text, _)| {
                std::iter::once(0)
                    .chain(text.match_indices('\n').map(|(i, _)| i as u32 + 1))
                    .collect()
            })
            .collect();
        for (ci, which, body, file) in bodies.iter().chain(&copies) {
            if matches!(which, BodyRef::Fn(fi) if left_out.contains(&(*ci, *fi))) {
                continue;
            }
            let file_ix = parsed.iter().position(|(p, ..)| p == file).unwrap_or(0) as u32;
            let (_, text, _) = &parsed[file_ix as usize];
            // The lines lowering names are those of the body's own text. It is
            // handed a line table of exactly that stretch (from the start of the
            // body's first line to its end), and the stretch is in the key: lowering
            // cannot read a line the key does not hold.
            let from = body.header.start.min(body.range.start);
            let to = body.header.end.max(body.range.end).min(text.len() as u32);
            let starts = &line_starts[file_ix as usize];
            let line = starts.partition_point(|s| *s <= from) as u32;
            let line_start = starts[line as usize - 1];
            let stretch = &text[line_start as usize..to as usize];
            // As wide as the mod's things, as the link lays the frame out: a thing
            // kept in a var takes its six values there [C19; lang-core-2].
            let layout = patina_ir::lower::with_thing_width(names.wide_things, || {
                frame::layout(&units[*ci])
            });
            let resumable = matches!(which, BodyRef::Fn(fi) if units[*ci].fns[*fi].waits);
            let key = key(&(body, line, stretch, file_ix, &layout, resumable, &names));
            let lower = || {
                lower_body(
                    body,
                    &layout,
                    &line_table(line, line_start, stretch),
                    file_ix,
                    resumable,
                    &names,
                )
            };
            let l = match self.lowers.get(key, build_no) {
                Some(l) => {
                    stats.lowers_reused += 1;
                    if self.verify && lowered_text(&lower()) != lowered_text(&l) {
                        diagnostics.push(
                            Diagnostic::error(
                                "P0991",
                                patina_syntax::TextRange::new(from, from),
                                format!(
                                    "the compiler reused code for `{}` that no longer holds (a compiler bug)",
                                    body.qualified
                                ),
                            )
                            .in_file(file),
                        );
                    }
                    l
                }
                None => {
                    stats.lowered += 1;
                    let l = Arc::new(lower());
                    self.lowers.insert(key, Arc::clone(&l), build_no);
                    l
                }
            };
            // A paused call is found again by its function's id and its site's [M4].
            if let Some(clash) = function_clash(&mut waiting, &l.sites_wait) {
                diagnostics.push(
                    Diagnostic::error(
                        "P0817",
                        body.header,
                        format!("{clash}, so a paused call could not tell them apart"),
                    )
                    .help("rename one of the two functions (ids are made from a function's name; two that clash is a rare accident)")
                    .in_file(file),
                );
            }
            for clash in site_clashes(&body.qualified, &l.sites_wait) {
                diagnostics.push(
                    Diagnostic::error(
                        "P0817",
                        body.header,
                        format!("{clash}, so a paused call could not tell them apart"),
                    )
                    .help("word one of the two waits differently (ids are made from what a wait says; two that clash is a rare accident)")
                    .in_file(file),
                );
            }
            lowered.push((*ci, *which, l));
        }
        self.sweep(build_no);
        if diagnostics.iter().any(Diagnostic::is_error) {
            return Build {
                diagnostics,
                linked: None,
                stats,
                ledger,
                drafts,
            };
        }

        let persist = |part: &str| versions.get(part).copied().unwrap_or(1);
        // What the build declares a draft: nothing, in a release.
        let declared_drafts: &[String] = if self.release { &[] } else { &drafts };
        let mut effects = Vec::new();
        for h in &handler_effects {
            for s in &h.sites {
                let file_ix = parsed.iter().position(|(p, ..)| *p == s.file).unwrap_or(0);
                let index = LineIndex::new(&parsed[file_ix].1);
                let lc = index.line_col(s.range.start);
                effects.push(patina_backend::EffectRecord {
                    handler: h.name.clone(),
                    kind: s.kind,
                    key: s.key.clone(),
                    field: s.field,
                    pos: patina_ir::SrcPos {
                        file: file_ix as u32,
                        line: lc.line,
                        col: lc.col,
                    },
                });
            }
        }
        let input = LinkInput {
            marks: &fn_marks,
            mod_id,
            key_ns: prelude.key_ns(mod_id),
            files,
            units: &units,
            bodies: lowered
                .iter()
                .map(|(c, h, l)| (*c, *h, l.as_ref()))
                .collect(),
            persist: &persist,
            drafts: declared_drafts,
            ledger: ledger_before,
            uses: &self.uses,
            manifest: self.manifest.as_deref(),
            conserved: &conserved,
            conserved_owners: &conserved_owners,
            foreign: &foreign,
            prelude: &prelude,
            effects,
            access,
            wide_things: names.wide_things,
            settings_read: bodies
                .iter()
                .filter(|(_, _, body, _)| {
                    let mut reads = false;
                    patina_sema::thir::walk(&body.stmts, &mut |n| {
                        if let patina_sema::thir::Node::Expr(e) = n
                            && matches!(e.kind, patina_sema::thir::ExprKind::Setting(_))
                        {
                            reads = true;
                        }
                        !reads
                    });
                    reads
                })
                .map(|(ci, _, _, _)| *ci)
                .collect(),
            assets: &self.assets,
            data_texts: &data_texts,
            data: &self.data,
        };
        match self.backend.link(&input) {
            Ok(mut linked) => {
                // What a release of this build keeps for later ones besides its
                // parts' shapes (Manifold's: the run's player kept at a paused
                // task's bottom [B6; Q36]).
                self.backend.record_release(&linked, &mut ledger);
                // What the save does to the running game [O5].
                let names = CheckCx {
                    units: &units,
                    prelude: &prelude,
                    assets: &self.assets,
                    conserved: &conserved,
                    dialect,
                };
                // What its units offer to other mods: a trait that is `pub`,
                // its own or a dependency's.
                let offered: Vec<String> = units
                    .iter()
                    .filter(|c| c.is_attached())
                    .flat_map(|c| {
                        let prelude = &prelude;
                        c.offers.iter().filter_map(move |(t, _)| {
                            let name = &prelude.traits.get(*t as usize)?.name;
                            (prelude.is_foreign(name) || prelude.publics.contains(name))
                                .then(|| format!("{}:{name}", patina_sema::items::snake(&c.name)))
                        })
                    })
                    .collect();
                // The saved parts the reload check compares: each unit's.
                let saved_parts: Vec<Vec<SavedPart>> = units
                    .iter()
                    .map(|c| {
                        if c.is_attached() {
                            self.backend.saved_parts(c)
                        } else {
                            Vec::new()
                        }
                    })
                    .collect();
                let after = ReloadShape::of(
                    &units,
                    &saved_parts,
                    &names,
                    &self.uses,
                    &conserved,
                    &part_kinds,
                    &linked.replicated_parts,
                    &offered,
                    &versions,
                    declared_drafts,
                );
                let before = self
                    .last
                    .clone()
                    .unwrap_or_else(|| ReloadShape::from_ledger(ledger_before));
                // The vars each unit's `upgrade` sets: theirs to carry over.
                let mut upgraded: BTreeMap<String, std::collections::BTreeSet<String>> =
                    BTreeMap::new();
                for (ci, which, body, _) in &bodies {
                    if !matches!(which, BodyRef::Upgrade) {
                        continue;
                    }
                    let c = &units[*ci];
                    let set = upgraded.entry(c.name.clone()).or_default();
                    patina_sema::thir::walk(&body.stmts, &mut |node| {
                        if let patina_sema::thir::Node::Stmt(patina_sema::thir::Stmt::Assign {
                            place: patina_sema::thir::Place::Var(i),
                            ..
                        }) = node
                            && let Some(v) = c.vars.get(*i)
                        {
                            set.insert(v.name.clone());
                        }
                        true
                    });
                }
                let said = reload::check(
                    &before,
                    &after,
                    &units,
                    &saved_parts,
                    &names,
                    &conserved_ranges,
                    &upgraded,
                    reload::Live::of(&self.backend.bundle().description.features),
                    &prelude,
                );
                let mut warnings = said.diagnostics;
                warnings.sort_by(|a, b| {
                    (a.file.as_str(), a.range.start).cmp(&(b.file.as_str(), b.range.start))
                });
                // A save that would lose items or coins is refused (Q10): nothing is
                // written, and the game keeps what it runs.
                let refused = warnings.iter().any(|d| d.is_error());
                diagnostics.extend(warnings);
                if refused {
                    return Build {
                        diagnostics,
                        linked: None,
                        stats,
                        ledger,
                        drafts,
                    };
                }
                // The component carries the shape it is: whoever builds this folder
                // next reads what the game was given from the component itself.
                linked.component = after.into_component(std::mem::take(&mut linked.component));
                // An edit the engine refuses the whole reload for leaves the game
                // running what it ran: the next save is compared with that, so
                // saving the edit again says so again, and taking it back says
                // nothing (D55). A build the engine takes is what it runs.
                if !said.refused {
                    self.last = Some(after);
                }
                Build {
                    diagnostics,
                    linked: Some(linked),
                    stats,
                    ledger,
                    drafts,
                }
            }
            Err(e) => {
                diagnostics.push(Diagnostic::error(
                    "P0990",
                    patina_syntax::TextRange::default(),
                    format!("the compiler could not build this mod (a compiler bug): {e}"),
                ));
                Build {
                    diagnostics,
                    linked: None,
                    stats,
                    ledger,
                    drafts,
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/src/lib_test.rs"]
mod tests;

/// Whether `d`, a value that isn't written out (P0408, P0409, P0419), is about a value
/// a syntax error cut short: one between the value and the first word of the line
/// after it (`let fee = 5%`, `var f = 5.`). The syntax error is said; the value it
/// broke isn't said again (independent audit, 2026-12-05, finding 12).
fn broken_by_syntax(text: &str, errors: &[patina_syntax::TreeSyntaxError], d: &Diagnostic) -> bool {
    if !matches!(d.code, "P0408" | "P0409" | "P0419") {
        return false;
    }
    let from = d.range.end as usize;
    let rest = text.get(from..).unwrap_or("");
    let line_end = rest.find('\n').map_or(text.len(), |i| from + i + 1);
    let next = text
        .get(line_end..)
        .and_then(|r| r.find(|c: char| !c.is_whitespace()))
        .map_or(text.len(), |i| line_end + i);
    errors
        .iter()
        .any(|e| d.range.start <= e.range.start && e.range.start as usize <= next)
}

/// The diagnostics of a defaults holder's code (`held`) that nothing in `said`
/// already says: one over the same text as an error said of the trait's default (its
/// P0435) is the same mistake, and so is one a second holder of the same trait says
/// again (a thing's and a value's) [stage 39].
fn unsaid(held: Vec<Diagnostic>, said: &[Diagnostic]) -> Vec<Diagnostic> {
    let overlaps = |a: &Diagnostic, b: &Diagnostic| {
        a.file == b.file
            && a.range.start < b.range.end.max(b.range.start + 1)
            && b.range.start < a.range.end.max(a.range.start + 1)
    };
    let mut out: Vec<Diagnostic> = Vec::new();
    for d in held {
        let known = said.iter().any(|x| x.is_error() && overlaps(x, &d))
            || out.iter().any(|x| x.code == d.code && overlaps(x, &d));
        if !known {
            out.push(d);
        }
    }
    out
}
