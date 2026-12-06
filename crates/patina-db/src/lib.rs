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
//! component encoders run on every build.
//!
//! **A key leaves nothing out.** A stale result reused is a component that does not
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

use patina_ir::lower::{Lowered, lower_body};
use patina_ir::{SourceFile, frame};
use patina_manifold::{Backend, BodyRef, LinkInput, Linked, package::ShapeLedger, screens};
use patina_sema::{
    Assets, BodySyntax, CheckCx, ComponentSig, Diagnostic, FileItems, HostPrelude, Interface,
    ItemCx, TypedBody, check_body, file_items,
};
use patina_syntax::{LineIndex, Parse, ast, parse_file};

pub mod reload;
mod sha;
mod shape;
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

/// The body of a held call's function ([`patina_sema::FnSig::held`]): the call, on
/// the entity it is given, with the values it is given.
fn held(
    ci: usize,
    comp: &ComponentSig,
    fi: usize,
    call: &patina_sema::Held,
    components: &[ComponentSig],
    prelude: &patina_sema::HostPrelude,
) -> Option<TypedBody> {
    use patina_sema::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt};
    use patina_sema::{Held, Ty};
    let f = &comp.fns[fi];
    let range = patina_syntax::TextRange::empty(f.name_range.start);
    let locals: Vec<Local> = f
        .params
        .iter()
        .map(|p| Local {
            name: p.name.clone(),
            ty: p.ty,
            mutable: false,
            range,
        })
        .collect();
    let params: Vec<LocalId> = (0..locals.len() as u32).map(LocalId).collect();
    let local = |i: usize| Expr {
        kind: ExprKind::Local(LocalId(i as u32)),
        ty: f.params[i].ty,
        range,
    };
    let args: Vec<Expr> = (1..f.params.len()).map(local).collect();
    let made = match call {
        Held::Component { component, func } => {
            let (target, c) = components
                .iter()
                .enumerate()
                .find(|(_, c)| c.is_component() && c.name == *component)?;
            let (func, sig) = c.func(func)?;
            Expr {
                kind: ExprKind::RemoteCall {
                    entity: Box::new(local(0)),
                    component: target as u16,
                    func,
                    qualified: sig.qualified.clone(),
                    args,
                    fails: None,
                    waits: None,
                },
                ty: Ty::Unit,
                range,
            }
        }
        Held::Host { part, func } => {
            let mut on = local(0);
            if let Some(part) = part {
                let m = prelude.member(Ty::Entity, part)?;
                on = Expr {
                    kind: ExprKind::HostCall {
                        binding: m.id,
                        receiver: Box::new(on),
                        args: Vec::new(),
                        missing: None,
                    },
                    ty: m.result,
                    range,
                };
            }
            let m = prelude.member(on.ty, func)?;
            // The last parameters it does not hold default to `none`.
            let mut args = args;
            for p in m.params.iter().skip(args.len()) {
                args.push(Expr {
                    kind: ExprKind::None,
                    ty: p.ty,
                    range,
                });
            }
            Expr {
                kind: ExprKind::HostCall {
                    binding: m.id,
                    receiver: Box::new(on),
                    args,
                    missing: m
                        .target
                        .is_none()
                        .then(|| format!("this host has no `{func}`")),
                },
                ty: Ty::Unit,
                range,
            }
        }
    };
    Some(TypedBody {
        qualified: f.qualified.clone(),
        component: comp.name.clone(),
        component_index: ci as u16,
        kind: BodyKind::Fn,
        event: String::new(),
        locals,
        params,
        ret: Ty::Unit,
        fails: None,
        stmts: vec![Stmt::Expr(made)],
        range,
        header: range,
    })
}

/// What each dependency's surface declares `pub`, by mod: what an `import` may name
/// [D6, X1].
fn surface_names(
    surfaces: &[(String, String, String, Arc<Parse>)],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, module, _, parse) in surfaces {
        let names = out.entry(module.clone()).or_default();
        if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
            names.extend(
                sf.components()
                    .filter_map(|c| c.name())
                    .chain(sf.blocks().filter_map(|b| b.name()))
                    .chain(sf.enums().filter_map(|e| e.name()))
                    .chain(sf.structs().filter_map(|x| x.name()))
                    .chain(sf.traits().filter_map(|t| t.name()))
                    .chain(sf.amounts().filter_map(|a| a.name()))
                    .map(|n| n.text.clone()),
            );
        }
    }
    out
}

/// The body of the function that reads a var for another entity's code
/// ([`patina_sema::FnSig::getter`]): it gives the var back.
fn getter(ci: usize, comp: &ComponentSig, fi: usize, got: patina_sema::Got) -> TypedBody {
    use patina_sema::thir::{AmountOp, BodyKind, Expr, ExprKind, Local, LocalId, Place, Stmt};
    let f = &comp.fns[fi];
    let range = patina_syntax::TextRange::empty(f.name_range.start);
    // The function that changes a `pub var` for another component of its mod: the
    // var, changed by its one value as an assignment in its own code would [C3].
    if let patina_sema::Got::Set(var, op) = got {
        let ty = f.params.first().map_or(patina_sema::Ty::Error, |p| p.ty);
        return TypedBody {
            qualified: f.qualified.clone(),
            component: comp.name.clone(),
            component_index: ci as u16,
            kind: BodyKind::Fn,
            event: String::new(),
            locals: vec![Local {
                name: "value".into(),
                ty,
                mutable: false,
                range,
            }],
            params: vec![LocalId(0)],
            ret: patina_sema::Ty::Unit,
            fails: None,
            stmts: vec![Stmt::Assign {
                place: Place::Var(var),
                op,
                value: Expr {
                    kind: ExprKind::Local(LocalId(0)),
                    ty,
                    range,
                },
                range,
            }],
            range,
            header: range,
        };
    }
    let kind = match got {
        // An amount is read as how much its cell holds [O7].
        patina_sema::Got::Var(i) if matches!(comp.vars[i].ty, patina_sema::Ty::Amount(_)) => {
            ExprKind::AmountVar {
                op: AmountOp::Value,
                var: i,
                name: comp.vars[i].name.clone(),
                args: Vec::new(),
            }
        }
        patina_sema::Got::Var(i) | patina_sema::Got::Set(i, _) => ExprKind::Var(i),
        patina_sema::Got::Setting(i) => ExprKind::Setting(i),
    };
    TypedBody {
        qualified: f.qualified.clone(),
        component: comp.name.clone(),
        component_index: ci as u16,
        kind: BodyKind::Fn,
        event: String::new(),
        locals: Vec::new(),
        params: Vec::new(),
        ret: f.ret,
        fails: None,
        stmts: vec![Stmt::Return {
            value: Some(Expr {
                kind,
                ty: f.ret,
                range,
            }),
            range,
        }],
        range,
        header: range,
    }
}

/// The body of a handler whose code waits: it starts the function its code became,
/// handing on its values [M2].
fn starter(
    ci: usize,
    comp: &ComponentSig,
    hi: usize,
    fi: usize,
    hs: ast::Handler<'_>,
) -> TypedBody {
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
        component: comp.name.clone(),
        component_index: ci as u16,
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
                    component: ci as u16,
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

/// A body of the mod, as the build holds it: its component, which body, its typed
/// code and its file.
type Body = (usize, BodyRef, TypedBody, String);

/// The copies of the mod's generic functions its calls ask for, each in its generic
/// function's file, and the generic functions reached only through copies, which
/// are left out [X3; generics per type].
fn copies_of(
    components: &[ComponentSig],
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
        components,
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
            let (_, _, _, file) = generic(r.component, r.func)?;
            Some((
                usize::from(r.component),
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
    let left_out = instances::left_out(components, prelude, &all)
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
    pub mod_id: String,
    /// The mod's own scripts, then its dependencies' surfaces (`deps/<mod>.pta`):
    /// path, text and tree.
    pub files: Vec<(String, String, Arc<Parse>)>,
    /// How many of [`Self::files`] are the mod's own.
    pub own_files: usize,
    /// The mod's components, blocks and holders, then a dependency's `pub`
    /// components (each with `foreign` set).
    pub components: Vec<ComponentSig>,
    /// The host's prelude with the mod's and its dependencies' types declared.
    pub prelude: HostPrelude,
    pub assets: Assets,
    pub amounts: Vec<String>,
    /// Every checked body: its component, which body, the body, its file.
    pub bodies: Vec<(usize, BodyRef, TypedBody, String)>,
    /// The mod's screen and HUD files as this check read them, by path in the mod
    /// (`assets/ui/hud/counter.ui.ron`): what a rename follows into [C5].
    pub screens: Vec<(String, String)>,
    /// The mod's archetype files and patches of archetypes as this check read them,
    /// by path in the mod (`data/archetypes/magpie.ron`): a renamed component's keys
    /// follow into them [the owner's decision, 2026-12-05].
    pub archetypes: Vec<(String, String)>,
    /// Every `Script("…")` the mod's data files write (a quest's
    /// `Check(Script("world.Homes.has_bed"))`), by file and where inside its quotes:
    /// a renamed function, or its component, follows into them, as into brain files
    /// [Q1; the owner's decision, 2026-12-05].
    pub scripts: Vec<patina_sema::data::ScriptUse>,
}

impl Analysis {
    /// The names messages spell types with: the mod's and the prelude's.
    pub fn names(&self) -> CheckCx<'_> {
        CheckCx {
            components: &self.components,
            prelude: &self.prelude,
            assets: &self.assets,
            amounts: &self.amounts,
        }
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
    pub backend: Arc<Backend>,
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
    screens: BTreeMap<String, String>,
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
    /// The last build's functions that compute only, by component and function
    /// name [H3]: what the mod's surface marks ([`Db::interface`]).
    computes_only: BTreeSet<(String, String)>,
    /// What each of the last build's functions reads and changes, as its published
    /// interface says it, by component and function name [X6; Q40]
    /// ([`Db::published_interface`]).
    effects: BTreeMap<(String, String), String>,
    /// The last build's functions predicted code in another mod may call, by
    /// holder and function name [K3; base-lib-4]: what the surface marks.
    predictable: BTreeMap<(String, String), patina_sema::items::Predictable>,
    /// The mod's own functions that wait, by component and name: marked on its
    /// surface (`// waits`) [M3, X4].
    waiting: BTreeSet<(String, String)>,
    /// The dependencies `mod.toml` marks `optional = true`, by id [X5].
    optional_deps: BTreeSet<String>,
    /// A contract mod (its `kind` is contract): traits, enums and structs, no
    /// code [X2].
    contract: bool,
    /// The build stops once the mod is checked, before lowering: a surface's
    /// check.
    check_only: bool,
    /// What the last build's brain files named, by the brain file and the name as
    /// written: the component and member it was, its place's shape, and its line
    /// [H2]. An edit that takes the member away is also the script's error.
    brain_names: BTreeMap<(String, String), BrainName>,
    /// What the last build's screen files showed of the mod's vars [C5]: an edit
    /// that takes one away, or makes it no longer `sync`, is also the script's error.
    screen_vars: Vec<screens::Shown>,
    /// Keep what a check-only build knows ([`Db::set_keep_analysis`]).
    keep_analysis: bool,
    /// Build a release: no part declares a draft ([`Db::set_release`]).
    release: bool,
    /// The kinds this session first built each part with whose newest ledger row
    /// was written before kinds were recorded: that row's version and the kinds
    /// (D09). The old compiler wrote them into the row at its first build; a build
    /// writes no ledger now, so the session keeps them, and a later save that
    /// changes only kinds (an enum's cases) is a draft, not that release.
    adopted_kinds: BTreeMap<String, (u16, String)>,
    /// What the last check-only build knew, when kept.
    analysis: Option<Arc<Analysis>>,
}

/// A member a brain file named in the last build ([`Db::brain_names`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct BrainName {
    component: String,
    member: String,
    shape: patina_sema::brains::SlotShape,
    line: u32,
}

impl Db {
    pub fn new(backend: Arc<Backend>) -> Self {
        let prelude = backend.prelude();
        Db {
            host_shape: shape::host(&prelude),
            prelude,
            assets: Assets::default(),
            uses: Vec::new(),
            manifest: None,
            backend,
            files: BTreeMap::new(),
            screens: BTreeMap::new(),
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
            effects: BTreeMap::new(),
            predictable: BTreeMap::new(),
            waiting: BTreeSet::new(),
            optional_deps: BTreeSet::new(),
            contract: false,
            check_only: false,
            brain_names: BTreeMap::new(),
            screen_vars: Vec::new(),
            keep_analysis: false,
            release: false,
            adopted_kinds: BTreeMap::new(),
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
    /// A mod with an error says no function computes only.
    /// Whether any of the mod's files could declare something `pub`: without the
    /// word, its surface is empty, and [`Db::interface`]'s check is not needed.
    pub fn may_be_public(&self) -> bool {
        self.files.values().any(|t| t.contains("pub "))
    }

    /// The mod's surface as a release publishes it (`.patina/interface.pta`): its
    /// [`Db::interface`], each `pub fn` with the line that says what it reads and
    /// changes just above it [X6; Q40]. A dependent builds against the surface without
    /// them; the line is for the people who read the release.
    pub fn published_interface(&mut self, mod_id: &str) -> Interface {
        let mut surface = self.interface(mod_id);
        let effects = std::mem::take(&mut self.effects);
        surface.text = patina_sema::effects::mark(&surface.text, &effects);
        surface
    }

    pub fn interface(&mut self, mod_id: &str) -> Interface {
        self.check_only = true;
        let checked = self.build(mod_id, &ShapeLedger::default());
        self.check_only = false;
        let (computes, waits, predictable) = if checked.has_errors() {
            (BTreeSet::new(), BTreeSet::new(), BTreeMap::new())
        } else {
            (
                std::mem::take(&mut self.computes_only),
                std::mem::take(&mut self.waiting),
                std::mem::take(&mut self.predictable),
            )
        };
        let mut stats = Stats::default();
        let paths: Vec<String> = self.files.keys().cloned().collect();
        let parsed: Vec<(String, String, Arc<Parse>)> = paths
            .into_iter()
            .map(|path| {
                let text = self.files[&path].clone();
                let parse = self.parse(&text, &mut stats);
                (path, text, parse)
            })
            .collect();
        let files: Vec<(&str, &str, &patina_syntax::SyntaxNode)> = parsed
            .iter()
            .map(|(path, text, parse)| (path.as_str(), text.as_str(), &parse.tree))
            .collect();
        // Each `pub block`'s type key, from the definition its script is typed from
        // (the one whose name is the block's, as `patina_sema::blocks` finds it): a
        // dependent asks a found block by it [X5].
        let assets = &self.assets;
        Interface::of_marked(mod_id, &files, &computes, &waits, &predictable)
            .in_namespace(self.namespace.as_deref())
            .with_block_keys(|name| {
                let local = patina_sema::predict::snake(name);
                let mut found = assets.blocks().filter(|d| d.local_name() == local);
                match (found.next(), found.next()) {
                    (Some(d), None) => Some(d.key.clone()),
                    _ => None,
                }
            })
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

    pub fn set_screen(&mut self, path: &str, text: String) {
        self.screens.insert(path.to_string(), text);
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
        self.screens.remove(path);
    }

    /// A script, or a data file by its path in the mod (`data/quests/harvest.ron`).
    pub fn file(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str).or_else(|| {
            path.strip_prefix("data/")
                .and_then(|p| self.data.get(p))
                .map(String::as_str)
        })
    }

    pub fn screen(&self, path: &str) -> Option<&str> {
        self.screens.get(path).map(String::as_str)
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

    /// The members the last build's brain files named that this build's
    /// components no longer have, while the brain files still name them: an error
    /// at each one's component. Then this build's names are remembered for the
    /// next.
    fn brain_names_gone(&mut self, components: &[ComponentSig]) -> Vec<Diagnostic> {
        use patina_sema::brains::{HookMember, SlotShape};
        let mut out = Vec::new();
        let named = |file: &str, written: &str| {
            self.assets
                .brains()
                .flat_map(|b| b.slots.iter().map(move |s| (&b.file, s)))
                .chain(
                    self.assets
                        .trees()
                        .flat_map(|t| t.slots.iter().map(move |s| (&t.file, s))),
                )
                .any(|(f, s)| f == file && s.name == written)
        };
        for ((file, written), was) in &self.brain_names {
            let Some(c) = components
                .iter()
                .find(|c| c.is_component() && c.name == was.component)
            else {
                continue;
            };
            if c.member_range(&was.member).is_some() || !named(file, written) {
                continue;
            }
            let leaves = match was.shape {
                SlotShape::Score => "that consideration with no score",
                SlotShape::Condition => "that condition with no answer",
                SlotShape::Target => "that target with nothing to point at",
                SlotShape::Task => "that state with no task",
                SlotShape::Event => "that event unheard",
            };
            out.push(
                Diagnostic::error(
                    "P0490",
                    c.name_range,
                    format!(
                        "`{}` is named by {} (line {}): removing it leaves {leaves}",
                        was.member,
                        patina_sema::brains::file_name(file),
                        was.line
                    ),
                )
                .help("put it back, or change the brain file: until then the brain's slot takes its default")
                .in_file(&c.file),
            );
        }
        self.brain_names.clear();
        for c in components.iter().filter(|c| c.is_component()) {
            for h in &c.hooks {
                let member = match h.member {
                    HookMember::Fn(i) => c.fns[i].name.clone(),
                    HookMember::Setting(i) => c.settings[i].name.clone(),
                    HookMember::Var(i) => c.vars[i].name.clone(),
                };
                self.brain_names.insert(
                    (h.file.clone(), h.written.clone()),
                    BrainName {
                        component: c.name.clone(),
                        member,
                        shape: h.shape,
                        line: h.line,
                    },
                );
            }
        }
        out
    }

    fn file_items(
        &mut self,
        path: &str,
        text: &str,
        parse: &Parse,
        amounts: &[String],
        prelude: &HostPrelude,
        types: Key,
    ) -> Arc<FileItems> {
        let key = key(&(path, text, amounts, types));
        if let Some(i) = self.items.get(key, self.builds) {
            return i;
        }
        let i = Arc::new(file_items(
            path,
            &parse.tree,
            &ItemCx {
                prelude,
                assets: &self.assets,
                src: text,
                amounts,
                file: path,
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
        let mut components: Vec<ComponentSig> = Vec::new();
        let mut editor: Vec<ComponentSig> = Vec::new();
        // Every file's amount types first: each file's items see every amount.
        let mut amounts: Vec<String> = Vec::new();
        let mut parses = Vec::new();
        let mut amount_ranges: Vec<(String, patina_syntax::TextRange, String)> = Vec::new();
        // The mod's enums, structs and traits join the prelude's: every file sees
        // them.
        let mut prelude = self.prelude.clone();
        prelude.module = mod_id.to_string();
        prelude.screens = self
            .assets
            .iter()
            .filter(|(_, kind)| *kind == "screen_subject")
            .filter_map(|(k, _)| k.rsplit_once('#'))
            .map(|(key, about)| (key.to_string(), about.to_string()))
            .collect();
        prelude.deps = self.interfaces.keys().cloned().collect();
        prelude.optional = self.optional_deps.clone();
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
            amounts.extend(patina_sema::items::amounts_of(&parse.tree));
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
        // A dependency's `pub amount`s, after the mod's own: the mod's code names
        // them, mints one where its owner grants that, and hands them to the
        // owner's functions [X4; rung 13]. Each with its mod.
        let mut amount_owners: Vec<(usize, String)> = Vec::new();
        for (_, module, _, parse) in &surfaces {
            for a in patina_sema::items::amounts_of(&parse.tree) {
                if !amounts.contains(&a) {
                    amount_owners.push((amounts.len(), module.clone()));
                    amounts.push(a);
                }
            }
        }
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
            // A struct's field may name a conserved amount [A6; lang-core-4].
            prelude.amount_names = amounts.clone();
            for (file, d) in patina_sema::prelude::declare_types_from(&mut prelude, &trees) {
                diagnostics.push(d.in_file(&file));
            }
        }
        // What each dependency's surface lists of its components' functions: what
        // a brain file may name as `Script("mod:name")` [X4, H2].
        let dep_fns: Vec<patina_sema::brains::DepFn> = surfaces
            .iter()
            .flat_map(|(_, module, text, parse)| {
                patina_sema::brains::surface_fns(&prelude, module, text, &parse.tree)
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
        // Each dependency's `pub` component, and the name it is held under: one the
        // mod's own components or another dependency's also have is held qualified
        // (`beltworks.Conveyor`), and named so or through an `import` [X1].
        let mut own_names: BTreeSet<String> = BTreeSet::new();
        {
            let mut own: BTreeSet<String> = BTreeSet::new();
            for (_, _, parse) in &parses {
                if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
                    own.extend(
                        sf.components()
                            .filter_map(|c| c.name())
                            .chain(sf.blocks().filter_map(|b| b.name()))
                            .chain(sf.item_kinds().filter_map(|i| i.name()))
                            .map(|n| n.text.clone()),
                    );
                    own_names.extend(
                        sf.enums()
                            .filter_map(|e| e.name())
                            .chain(sf.structs().filter_map(|x| x.name()))
                            .chain(sf.traits().filter_map(|t| t.name()))
                            .chain(sf.amounts().filter_map(|a| a.name()))
                            .map(|n| n.text.clone()),
                    );
                }
            }
            own_names.extend(own.iter().cloned());
            let mut theirs: Vec<(String, String)> = Vec::new();
            for (_, module, _, parse) in &surfaces {
                if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
                    // Its `pub block`s too: a block type is named as a component
                    // is, so one two dependencies share is P0609 written bare [X5].
                    let blocks = sf.blocks().filter(|b| b.is_pub()).filter_map(|b| b.name());
                    for n in sf.components().filter_map(|c| c.name()).chain(blocks) {
                        theirs.push((module.clone(), n.text.clone()));
                    }
                }
            }
            for (m, n) in &theirs {
                let shared = own.contains(n) || theirs.iter().any(|(m2, n2)| n2 == n && m2 != m);
                let held = if shared {
                    format!("{m}.{n}")
                } else {
                    n.clone()
                };
                prelude.dep_components.push((m.clone(), n.clone(), held));
            }
        }
        // Each dependency's `sync(viewers)` vars, by its components' keys [A5].
        for (_, module, text, _) in &surfaces {
            for (c, v) in patina_sema::interface::viewers_vars(text) {
                let key = format!(
                    "{}:{}.{v}",
                    prelude.key_ns(module),
                    patina_sema::predict::snake(&c)
                );
                prelude.dep_viewers.insert(key);
            }
        }
        // Each component's key, in its mod's key namespace: a team kind's entry is
        // keyed like its component [M6; rung 13].
        for (_, module, _, parse) in &surfaces {
            if let Some(sf) = patina_syntax::ast::SourceFile::cast(&parse.tree) {
                for c in sf.components() {
                    if let Some(n) = c.name() {
                        let key = format!(
                            "{}:{}",
                            prelude.key_ns(module),
                            patina_sema::predict::snake(&n.text)
                        );
                        let held = prelude.component_name("", Some(module), &n.text);
                        prelude.component_keys.insert(held, key);
                    }
                }
            }
        }
        // Each file's `import`s, checked against the dependencies' surfaces [D6, X1].
        for (path, _, parse) in &parses {
            let found = patina_sema::items::imports_of(
                &prelude,
                path,
                &parse.tree,
                &surface_names(&surfaces),
                &own_names,
            );
            for d in found.diagnostics {
                diagnostics.push(d.in_file(path));
            }
            prelude.imports.extend(found.imports);
        }
        for (_, _, parse) in &parses {
            if let Some(sf) = patina_syntax::ast::SourceFile::cast(&parse.tree) {
                for c in sf.components() {
                    if let Some(n) = c.name() {
                        let key = format!("{namespace}:{}", patina_sema::predict::snake(&n.text));
                        prelude.component_keys.insert(n.text.clone(), key);
                    }
                }
            }
        }
        let data_check = patina_sema::data::check(&prelude, &self.assets, &self.data, &namespace);
        diagnostics.extend(data_check.diagnostics);
        // The words its data files write for `text` fields: the mod's catalog's
        // [data-text-keys].
        let data_texts = data_check.texts;
        // Its `Script("…")`s, checked once the components are known [Q1]. Their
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
                diagnostics
                    .push(Diagnostic::error(e.code, e.range, e.message.clone()).in_file(path));
            }
            if self.contract {
                for d in patina_sema::interface::contract_check(&parse.tree) {
                    diagnostics.push(d.in_file(path));
                }
            }
            let items = self.file_items(path, &text, &parse, &amounts, &prelude, types_shape);
            diagnostics.extend(
                items
                    .diagnostics
                    .iter()
                    .filter(|d| !broken_by_syntax(&text, &parse.errors, d))
                    .cloned()
                    .map(|d| d.or_file(path)),
            );
            for a in &items.amounts {
                amount_ranges.push((a.name.clone(), a.name_range, path.clone()));
            }
            for c in &items.components {
                // A component's name is its own. The functions of a struct or of a
                // type an `extend` adds to are held under the type's name, by as many
                // holders as there are places that add some (the struct itself, an
                // `extend` in each file): those are not declared twice.
                if let Some(first) = components
                    .iter()
                    .chain(&editor)
                    .find(|x| x.name == c.name && (x.is_component() || c.is_component()))
                {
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
                if c.is_editor() {
                    editor.push(c.clone());
                } else {
                    components.push(c.clone());
                }
            }
            parsed.push((path.clone(), text, parse));
        }
        // Editor code (brushes, gizmos) after every component of the game [E1]: the
        // game's components keep the places they have in a mod without it, so its
        // frame table, and every byte of the game's code, is the same.
        components.append(&mut editor);
        // A dependency's `pub` components, as its surface declares them: their
        // `pub` functions, which the mod's code calls on another entity through the
        // host [X4; rung 13]. After the mod's own, each flagged as its mod's and
        // its functions named `<mod>::<Component>.<fn>`. They have no code here.
        let own_components = components.len();
        for (path, module, text, parse) in &surfaces {
            let items = self.file_items(path, text, parse, &amounts, &prelude, types_shape);
            for c in items
                .components
                .iter()
                .filter(|c| c.is_component() && c.public)
            {
                // Held under its own name, or qualified where another has it [X1].
                let held = prelude.component_name("", Some(module), &c.name);
                // A glue mod's holder for it shares its name [crossmod-1 G].
                if components
                    .iter()
                    .any(|x| x.name == held && x.glue_for.is_none())
                {
                    continue;
                }
                let mut c = c.clone();
                c.foreign = Some(module.clone());
                // What it offers is its own mod's to declare and answer: the
                // dependent keeps only the offered traits' events, heard on it
                // through `needs` like its own `pub event`s [X3].
                c.offers.clear();
                // A function its surface marks `// waits` waits, so a call to it
                // waits with it (M3) or is refused where that isn't built (P0215).
                let waits = patina_sema::interface::marked(text, patina_sema::interface::WAITS);
                // Its `internal fn`s, named on its surface: a call of one is refused
                // with why (P0230).
                c.internal_fns = patina_sema::interface::internal_fns(text)
                    .into_iter()
                    .filter(|(comp, _)| *comp == c.name)
                    .map(|(_, f)| f)
                    .collect();
                let holder = c.name.clone();
                for f in &mut c.fns {
                    // Its surface names its own mod's components bare: each `with`
                    // is the one the mod holds as that mod's [X1].
                    for w in f.params.iter_mut().flat_map(|p| p.with.iter_mut()) {
                        if let Some((.., held)) = prelude
                            .dep_components
                            .iter()
                            .find(|(m, n, _)| m == module && n == w)
                        {
                            *w = held.clone();
                        }
                    }
                    f.qualified = format!("{module}::{}", f.qualified);
                    // As its own wait: what `mark_waits` starts from.
                    f.waits_itself = waits.contains(&(holder.clone(), f.name.clone()));
                    f.waits = f.waits_itself;
                    f.predictable =
                        patina_sema::interface::predictable_mark(text, &holder, &f.name);
                }
                c.name = held;
                components.push(c);
            }
            // Its `pub block`s: the dependent asks a block a query found whether it
            // is one (`thing.block?.Conveyor`) [X5]. Only their names and the type
            // keys their surface names: their code and definitions stay with their
            // mod.
            for c in items.components.iter().filter(|c| c.is_block() && c.public) {
                let mut c = c.clone();
                c.foreign = Some(module.clone());
                c.offers.clear();
                c.fns.clear();
                c.handlers.clear();
                c.needs.clear();
                if let Some(b) = &mut c.block {
                    b.def = None;
                    b.key = patina_sema::interface::block_key(text, &c.name);
                }
                // Held under its own name, or qualified where another has it [X1].
                c.name = prelude.component_name("", Some(module), &c.name);
                components.push(c);
            }
            // Its `extend` blocks' `pub` functions: called on the dependent's own
            // values, run as their mod, beside any `extend` of the same type the
            // dependent writes (a call finds its function by name) [K2c; base-lib-4].
            for c in items
                .components
                .iter()
                .filter(|c| matches!(c.holder, patina_sema::items::Holder::Extend(_)))
            {
                let mut c = c.clone();
                c.foreign = Some(module.clone());
                c.fns.retain(|f| f.public);
                if c.fns.is_empty() {
                    continue;
                }
                let holder = c.name.clone();
                for f in &mut c.fns {
                    f.qualified = format!("{module}::{}", f.qualified);
                    f.predictable =
                        patina_sema::interface::predictable_mark(text, &holder, &f.name);
                }
                components.push(c);
            }
        }
        // The dependencies' surfaces come after the mod's own files: a default's
        // code is in one, and its lines are that file's.
        let own_files = parsed.len();
        for (path, _, text, parse) in surfaces {
            parsed.push((path, text, parse));
        }

        // A glue mod's `extend dep.Component: Trait`, on the dependency's component
        // [X3; crossmod-1 G].
        for (file, d) in patina_sema::items::glue_targets(&prelude, &mut components) {
            diagnostics.push(d.in_file(&file));
        }
        // A function's parameter that takes one of the mod's components (`d: Door`)
        // [the owner's decision, 2026-12-05].
        for (file, d) in patina_sema::items::component_params(&prelude, &mut components) {
            diagnostics.push(d.in_file(&file));
        }
        // What each component leaves to its traits' defaults is its own function,
        // with the trait's code [X3].
        patina_sema::items::offered_defaults(&prelude, &mut components);
        for (file, d) in patina_sema::items::realm_events(&mut components) {
            diagnostics.push(d.in_file(&file));
        }
        // What another entity's code reads of a component's vars is a function of
        // that component [C3].
        patina_sema::items::remote_reads(
            &parsed[..own_files]
                .iter()
                .map(|(_, _, parse)| &parse.tree)
                .collect::<Vec<_>>(),
            &mut components,
        );
        // A call made on what a run has just spawned is a function of its own,
        // started to make it when the entity exists [T1].
        patina_sema::items::held_calls(
            &parsed[..own_files]
                .iter()
                .map(|(path, _, parse)| (path.as_str(), &parse.tree))
                .collect::<Vec<_>>(),
            &prelude,
            &mut components,
        );
        // An optional dependency's names outside `if mod` [X5; crossmod-1 O].
        for (file, d) in patina_sema::interface::optional_uses(
            &prelude,
            &components,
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
            &components,
            &parsed[..own_files]
                .iter()
                .map(|(path, _, parse)| (path.as_str(), &parse.tree))
                .collect::<Vec<_>>(),
        ) {
            diagnostics.push(d.in_file(&file));
        }
        // What only the whole mod can say: each struct and component has what its
        // traits promise [X3], and no two declarations make one engine key.
        for (file, d) in patina_sema::items::check_mod(&prelude, &components, &amount_ranges) {
            diagnostics.push(d.in_file(&file));
        }
        // Editor code [E1 to E5]: each gizmo reads its component's settings and vars,
        // and each brush has the shape a stroke runs.
        for (file, d) in patina_sema::editor::gizmo_targets(&mut components) {
            diagnostics.push(d.in_file(&file));
        }
        for (file, d) in patina_sema::editor::check_brushes(&prelude, &components) {
            diagnostics.push(d.in_file(&file));
        }
        // The mod's brain files against its components, both ways: each
        // `Script("…")` names something of the shape its place needs, and each
        // component learns its brains and hooks [H2].
        for (file, d) in
            patina_sema::brains::check_mod(&prelude, &self.assets, &mut components, &dep_fns)
        {
            diagnostics.push(d.in_file(&file));
        }
        // A member the last build's brain files named, taken away since (in
        // `patina watch` and the studio, which hold the last build): the script's
        // error too, at its component [H2, open question 10].
        diagnostics.extend(self.brain_names_gone(&components));
        // Bodies: checked per handler and function, reused when neither the body nor
        // the mod's signatures changed.
        // Which functions wait: theirs and their callers' [M3].
        patina_sema::items::mark_waits(&mut components);
        patina_sema::items::waiting_timers(&mut components);
        // Which settings point at a placed thing carrying one of the mod's
        // components [M1].
        patina_sema::items::placed_things(&prelude, &mut components);
        // What each handler of one of the mod's events is given [T7].
        for (file, d) in patina_sema::items::event_values(&prelude, &mut components) {
            diagnostics.push(d.in_file(&file));
        }
        // A trait's function can't [X3].
        for (file, d) in patina_sema::items::trait_waits(&prelude, &components) {
            diagnostics.push(d.in_file(&file));
        }

        // Persist versions: each part's saved shape (O5), its fields by name and
        // type and by declared kind. A shape no release had is a draft of the next
        // version (D09). An upgrade reads what earlier releases saved, typed by the
        // newest of them that had each var. `ledger` is what a publish of this build
        // records.
        let mut ledger = ledger.clone();
        // The rows from before kinds were recorded, as this session first read them.
        let mut ledger_before = ledger_before.clone();
        for (part, (version, kinds)) in &self.adopted_kinds {
            ledger_before.adopt_kinds(part, *version, kinds);
            ledger.adopt_kinds(part, *version, kinds);
        }
        let ledger_before = &ledger_before;
        let mut versions = BTreeMap::new();
        let mut drafts: Vec<String> = Vec::new();
        // Each part's declared kinds, a field each, by local id.
        let mut part_kinds: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut olds: Vec<Vec<(String, patina_sema::Ty)>> = Vec::new();
        // By component, each synced optional of a niche an older release saved by
        // its value, which the upgrade carries as `None` when it was 0 [R9-4].
        let mut niche_carries: BTreeMap<usize, Vec<(String, usize)>> = BTreeMap::new();
        // The enums an upgrade reads as a release saved them, where their cases have
        // changed since: each a type of its own, after the prelude's [O5; versioning-2].
        let mut saved_enums: Vec<(String, Vec<String>)> = Vec::new();
        {
            let names = CheckCx {
                components: &components,
                prelude: &prelude,
                assets: &self.assets,
                amounts: &amounts,
            };
            for c in &components {
                let mut fields: Vec<(String, patina_sema::Ty)> = Vec::new();
                // An item's state parts are versioned as a component's are, so a
                // changed var set between releases is a draft [items-1, I-E8].
                let parts = if c.is_item() {
                    patina_manifold::item_kinds::item_parts(c)
                        .into_iter()
                        .filter(|p| !p.settings && !p.vars.is_empty())
                        .collect()
                } else {
                    patina_manifold::decls::parts(c)
                };
                for part in parts {
                    // A dependency's settings part (on its surface since
                    // ladder-on-base C2) is its mod's alone: this mod neither versions,
                    // drafts nor records it in its ledger, as no build before C2 saw it.
                    if c.foreign.is_some() && part.settings {
                        continue;
                    }
                    let shape: Vec<String> = part
                        .vars
                        .iter()
                        .map(|&i| {
                            let (name, ty, _) = part.member(c, i);
                            format!("{name}:{}", crate::reload::shape_ty(ty, &names))
                        })
                        .collect();
                    // What the engine is told of the part: the declared kinds, from
                    // the function the declarations are encoded from (call H).
                    let schema = patina_manifold::decls::part_schema(
                        c,
                        &part,
                        &prelude,
                        &self.backend.resolved.asset_registries,
                        patina_manifold::decls::component_words(&self.backend.bundle),
                    );
                    let kinds = patina_manifold::package::kinds_text(&schema);
                    part_kinds.insert(
                        part.local_id.clone(),
                        schema
                            .iter()
                            .map(|(_, kind)| patina_manifold::package::kind_text(kind))
                            .collect(),
                    );
                    // A struct renamed with `was` is the struct a row names by an old
                    // name: the rename changes no version [Q7].
                    let renamed = &prelude.struct_were;
                    // A synced optional of a niche is the engine's `Option` now, which a
                    // row without kinds declared as its value [R9-4].
                    let retagged = part.screen_reads()
                        && part
                            .vars
                            .iter()
                            .any(|&i| patina_manifold::decls::tagged_niche(part.member(c, i).1));
                    let v = match ledger_before.version_retagged(
                        &part.local_id,
                        &shape.join(","),
                        &kinds,
                        renamed,
                        retagged,
                    ) {
                        Ok(p) => {
                            if p.draft {
                                drafts.push(part.local_id.clone());
                            } else if ledger_before
                                .newest(&part.local_id)
                                .is_some_and(|row| row.kinds.is_none())
                            {
                                self.adopted_kinds
                                    .insert(part.local_id.clone(), (p.version, kinds.clone()));
                            }
                            // It is the version the lookup gave.
                            let _ = ledger.record_retagged(
                                &part.local_id,
                                &shape.join(","),
                                &kinds,
                                renamed,
                                retagged,
                            );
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
                    if retagged && c.foreign.is_none() {
                        let carried =
                            patina_manifold::upgrade::niche_carries(c, &part, ledger_before, v);
                        if !carried.is_empty() {
                            niche_carries.entry(olds.len()).or_default().extend(carried);
                        }
                    }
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
                            if fields.iter().any(|(f, _)| f == n) {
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
                                        let name = format!("{t} as saved");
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
                            }
                        }
                    }
                }
                fields.sort_by(|a, b| a.0.cmp(&b.0));
                olds.push(fields);
            }
        }
        for (name, cases) in saved_enums {
            prelude.enums.push(patina_sema::prelude::EnumSig {
                name,
                cases,
                public: false,
            });
        }
        for (c, fields) in components.iter_mut().zip(olds) {
            if let Some(u) = &mut c.upgrade {
                u.old_fields = fields;
            }
        }
        // Everything a body's check reads besides its own text: what the mod
        // declares, and where (`shape`).
        let (mod_shape, mod_places) = {
            let mut sides = Sides::default();
            shape::types(&prelude, self.host_shape, &mut sides);
            shape::components(&components, &mut sides);
            let (what, places) = sides.keys();
            (key(&(what, &amounts)), places)
        };
        let mut bodies: Vec<(usize, BodyRef, TypedBody, String)> = Vec::new();
        // What the database's own check found (`set_verify`).
        let mut stale: Vec<Diagnostic> = Vec::new();
        for (ci, comp) in components.iter().enumerate() {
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
            let named =
                |n: Option<&patina_syntax::SyntaxToken>| n.is_some_and(|n| n.text == comp.name);
            let members: Vec<_> = match comp.holder {
                patina_sema::Holder::Component => match sf.components().find(|c| named(c.name())) {
                    Some(c) => c.members().collect(),
                    None => continue,
                },
                patina_sema::Holder::Block => match sf.blocks().find(|b| named(b.name())) {
                    Some(b) => b.members().collect(),
                    None => continue,
                },
                patina_sema::Holder::Brush => match sf.brushes().find(|b| named(b.name())) {
                    Some(b) => b.members().collect(),
                    None => continue,
                },
                patina_sema::Holder::Item => match sf.item_kinds().find(|i| named(i.name())) {
                    Some(i) => i.members().collect(),
                    None => continue,
                },
                // A gizmo is named for its component [E5].
                patina_sema::Holder::Gizmo => match sf.gizmos().find(|g| {
                    g.target()
                        .and_then(|t| t.name())
                        .is_some_and(|n| comp.gizmo_for.as_ref().is_some_and(|(c, _)| *c == n.text))
                }) {
                    Some(g) => g.members().collect(),
                    None => continue,
                },
                patina_sema::Holder::Struct(_) => match sf.structs().find(|s| named(s.name())) {
                    Some(s) => s.members().collect(),
                    None => continue,
                },
                // Every `extend` block of the type in the file, in order: the checker
                // holds them as one.
                patina_sema::Holder::Extend(_) => sf
                    .extends()
                    .filter(|e| named(e.path().last().copied()))
                    .flat_map(|e| e.members())
                    .collect(),
                // The functions at the top of the file [D4].
                patina_sema::Holder::Free => sf.top_fns().map(ast::Member::Fn).collect(),
            };
            // Each body with the file its code is in: the component's own, but for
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
                    if let Some(body) = held(ci, comp, fi, call, &components, &prelude) {
                        bodies.push((ci, BodyRef::Fn(fi), body, comp.file.clone()));
                    }
                    continue;
                }
                if let Some(got) = f.getter {
                    bodies.push((
                        ci,
                        BodyRef::Fn(fi),
                        getter(ci, comp, fi, got),
                        comp.file.clone(),
                    ));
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
                                .find(|x| x.name().is_some_and(|n| n.text == f.name))?;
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
                            components: &components,
                            prelude: &prelude,
                            assets: &self.assets,
                            amounts: &amounts,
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
                diagnostics.extend(cached.diagnostics.iter().cloned().map(|(d, moves)| {
                    let d = match moves {
                        true => d
                            .shifted(i64::from(start))
                            .unwrap_or_else(|| moved_out(&qualified, start)),
                        false => d,
                    };
                    d.in_file(file)
                }));
                bodies.push((
                    ci,
                    which,
                    cached.body.shifted(i64::from(start)),
                    file.to_string(),
                ));
            }
        }
        diagnostics.append(&mut stale);
        // A trait's defaults that nothing of the mod offers yet: checked as an
        // offering component's are, and never built [X3].
        for holder in patina_sema::items::unoffered_trait_holders(&prelude, &components) {
            let mut all = components.clone();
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
                                .find(|x| x.name().is_some_and(|n| n.text == f.name))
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
                        components: &all,
                        prelude: &prelude,
                        assets: &self.assets,
                        amounts: &amounts,
                    },
                    hi,
                    BodySyntax::Fn(fi, fs),
                );
                diagnostics.extend(checked.diagnostics.into_iter().map(|d| d.in_file(&h.file)));
            }
        }
        // What the compiler makes for a target a brain names that is a setting or
        // a `var` [H2]: a body of its component, lowered with the others.
        for (k, (ci, body)) in patina_sema::brains::target_getters(&prelude, &components)
            .into_iter()
            .enumerate()
        {
            let file = components[ci].file.clone();
            bodies.push((ci, BodyRef::Getter(k), body, file));
        }
        // A block timer whose code opens with a check that reads only the world: the
        // check, a function of its own, which the block system asks once for the
        // type's blocks due in one world in one tick (the engine note of B4).
        let checks: Vec<(usize, usize, TypedBody)> = bodies
            .iter()
            .filter_map(|(ci, which, body, _)| {
                let BodyRef::Fn(fi) = which else {
                    return None;
                };
                let c = &components[*ci];
                let hi = c.fns.get(*fi)?.timer?;
                if !c.is_block() {
                    return None;
                }
                let check = patina_sema::blocks::world_check_body(
                    body,
                    &c.handlers.get(hi)?.qualified,
                    &prelude,
                )?;
                Some((*ci, hi, check))
            })
            .collect();
        for (ci, hi, body) in checks {
            let file = components[ci].file.clone();
            bodies.push((ci, BodyRef::Check(hi), body, file));
        }
        // A dependency's function that waits, started or raced: a function of the
        // caller's component that makes the call and waits with it [lists-seams S4,
        // S5].
        let made = {
            let mut refs: Vec<&mut TypedBody> = bodies.iter_mut().map(|(_, _, b, _)| b).collect();
            patina_sema::remote_starts::add(&mut components, &mut refs)
        };
        for (ci, fi, body) in made {
            let file = components[ci].file.clone();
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
                            component,
                            func,
                            waits: Some(_),
                            ..
                        },
                    ..
                }) = node
                    && components[*component as usize].foreign.is_none()
                {
                    waited.insert((*component as usize, *func));
                }
                true
            });
        }
        for (ci, fi, body) in patina_sema::waiting::add(
            &mut components,
            &|ci, fi| {
                checked
                    .iter()
                    .find(|(c, f, _)| *c == ci && *f == fi)
                    .map(|(_, _, b)| b.clone())
            },
            &|ci, fi| waited.contains(&(ci, fi)),
        ) {
            let file = components[ci].file.clone();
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
                    component: *ci,
                    func: match which {
                        BodyRef::Fn(f) => Some(*f),
                        _ => None,
                    },
                    body,
                })
                .collect();
            let all = patina_sema::access::summaries(&ins, &components);
            bodies
                .iter()
                .zip(all)
                .map(|((ci, which, ..), a)| ((*ci, *which), a))
                .collect()
        };
        let (predicted_diags, handler_effects, predictable) = {
            let ins: Vec<patina_sema::predict::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, which, body, file)| patina_sema::predict::BodyIn {
                    component: *ci,
                    which: match which {
                        BodyRef::Handler(h) => patina_sema::predict::Which::Handler(*h),
                        BodyRef::Fn(f) => patina_sema::predict::Which::Fn(*f),
                        BodyRef::Upgrade
                        | BodyRef::Getter(_)
                        | BodyRef::Check(_)
                        | BodyRef::Instance(..) => patina_sema::predict::Which::Other,
                    },
                    body,
                    file,
                })
                .collect();
            patina_sema::predict::check(&components, &prelude, mod_id, &ins, &texts)
        };
        diagnostics.extend(predicted_diags);
        let predictable_fns: BTreeSet<String> = predictable
            .keys()
            .map(|&(ci, fi)| components[ci].fns[fi].qualified.clone())
            .collect();
        self.predictable = predictable
            .iter()
            .map(|(&(ci, fi), p)| {
                (
                    (
                        components[ci].name.clone(),
                        components[ci].fns[fi].name.clone(),
                    ),
                    *p,
                )
            })
            .collect();
        // Client code only changes how things look [P6; rung 14].
        {
            let ins: Vec<patina_sema::client::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, which, body, file)| patina_sema::client::BodyIn {
                    component: *ci,
                    func: match which {
                        BodyRef::Fn(f) => Some(*f),
                        _ => None,
                    },
                    body,
                    file,
                })
                .collect();
            diagnostics.extend(patina_sema::client::check(&components, &prelude, &ins));
        }
        // Editor code paints through its stroke and draws handles; nothing else
        // reaches it, and it reaches nothing else [E1 to E5; rung 16].
        {
            let ins: Vec<patina_sema::editor::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, which, body, file)| patina_sema::editor::BodyIn {
                    component: *ci,
                    body,
                    file,
                    function: match which {
                        BodyRef::Fn(fi) => components[*ci].fns.get(*fi).map(|f| f.name.as_str()),
                        _ => None,
                    },
                })
                .collect();
            diagnostics.extend(patina_sema::editor::check(&components, &prelude, &ins));
        }
        // A request's values came from a player's screen: kept unchecked is P0519 [A7].
        {
            let ins: Vec<patina_sema::screen_values::BodyIn<'_>> = bodies
                .iter()
                .map(
                    |(ci, which, body, file)| patina_sema::screen_values::BodyIn {
                        component: *ci,
                        which: match which {
                            BodyRef::Handler(h) => patina_sema::screen_values::Which::Handler(*h),
                            BodyRef::Fn(f) => patina_sema::screen_values::Which::Fn(*f),
                            _ => patina_sema::screen_values::Which::Other,
                        },
                        body,
                        file,
                    },
                )
                .collect();
            diagnostics.extend(patina_sema::screen_values::check(
                &components,
                &prelude,
                &ins,
            ));
        }
        // A brain's hooks: a score, a condition and a target compute only; a task
        // neither waits until something is true nor starts a task [H3, H4].
        let hooks = {
            let ins: Vec<patina_sema::hooks::BodyIn<'_>> = bodies
                .iter()
                .filter_map(|(ci, which, body, file)| match which {
                    BodyRef::Fn(fi) => Some(patina_sema::hooks::BodyIn {
                        component: *ci,
                        func: *fi,
                        body,
                        file,
                    }),
                    _ => None,
                })
                .collect();
            // A call on another entity is what its callee does: the mod's own by
            // its body, another mod's by its surface, when the engine runs it in
            // `read` mode [creatures-1 item 9, E3].
            let remote = patina_sema::hooks::Remote {
                deps: &dep_fns,
                in_read: self.backend.resolved.calls_in_read,
            };
            self.effects = patina_sema::effects::lines(&components, &prelude, &ins, remote);
            patina_sema::hooks::check(&components, &prelude, &ins, &texts, remote)
        };
        diagnostics.extend(hooks.diagnostics);
        diagnostics.extend(patina_sema::data::check_scripts(
            &data_scripts,
            &components,
            &hooks.computes_only,
        ));
        self.waiting = components
            .iter()
            .filter(|c| c.foreign.is_none())
            .flat_map(|c| {
                c.fns
                    .iter()
                    .filter(|f| f.public && f.waits)
                    .map(|f| (c.name.clone(), f.name.clone()))
            })
            .collect();
        self.computes_only = hooks
            .computes_only
            .iter()
            .map(|(ci, fi)| {
                (
                    components[*ci].name.clone(),
                    components[*ci].fns[*fi].name.clone(),
                )
            })
            .collect();
        // In each file, in source order.
        diagnostics.sort_by(|a, b| {
            (a.file.as_str(), a.range.start).cmp(&(b.file.as_str(), b.range.start))
        });

        // Screens bind only real, synced state.
        for (path, text) in &self.screens {
            let scripts = |file: &str| self.files.get(file).map(String::as_str);
            diagnostics.extend(screens::check(
                path,
                text,
                prelude.key_ns(mod_id),
                &components,
                &scripts,
            ));
        }
        // Both ways [C5]: a var the last build's screens showed, taken away or made
        // no longer `sync` since (in `patina watch` and the studio, which hold the
        // last build), is the script's error too, at its component or its var.
        let standing = {
            let scripts = |file: &str| self.files.get(file).map(String::as_str);
            let screen_text = |file: &str| self.screens.get(file).map(String::as_str);
            let (said, standing) = screens::gone(
                &self.screen_vars,
                prelude.key_ns(mod_id),
                &components,
                &screen_text,
                &scripts,
            );
            diagnostics.extend(said);
            standing
        };
        // What the next build holds to: what this one's screens show, and the vars
        // still in error, until they are back or no screen binds them.
        self.screen_vars = self
            .screens
            .iter()
            .flat_map(|(path, text)| {
                screens::shown(path, text, prelude.key_ns(mod_id), &components)
            })
            .chain(standing)
            .collect();

        // What the mod's calls need of the platform, against what its `mod.toml`
        // asks for in `uses` [FL C09]: in a build that read one (a mod folder's, the
        // language server's). With none there is nothing to hold the calls against.
        if let Some(manifest) = self.manifest.as_deref() {
            use patina_sema::permissions::Of;
            let ins: Vec<patina_sema::permissions::BodyIn<'_>> = bodies
                .iter()
                .map(|(ci, which, body, file)| patina_sema::permissions::BodyIn {
                    body,
                    file,
                    component: *ci,
                    of: match which {
                        BodyRef::Handler(hi) => Of::Handler(*hi),
                        BodyRef::Fn(fi) | BodyRef::Instance(fi, _) => Of::Fn(*fi),
                        _ => Of::Other,
                    },
                })
                .collect();
            diagnostics.extend(patina_sema::permissions::check(
                &prelude,
                &components,
                &ins,
                &patina_sema::permissions::Asked {
                    uses: &self.uses,
                    held: patina_manifold::package::held_without_asking(manifest),
                    manifest: Some(manifest),
                    block_state: patina_manifold::blocks::BUILD_STATE,
                },
            ));
        }
        // Minting a dependency's amount takes its owner's grant, which the mod asks
        // for in its `uses` [E7; rung 13]. The grant itself is the owner's data,
        // which the engine checks at load and at the mint.
        if !self.uses.iter().any(|u| u == "item.mint-granted") {
            for (_, _, body, file) in &bodies {
                patina_sema::thir::walk(&body.stmts, &mut |node| {
                    if let patina_sema::thir::Node::Expr(e) = node
                        && let patina_sema::thir::ExprKind::Mint { amount, .. } = &e.kind
                        && let Some((_, owner)) = amount_owners
                            .iter()
                            .find(|(i, _)| *i == usize::from(*amount))
                    {
                        let name = &amounts[usize::from(*amount)];
                        diagnostics.push(
                            Diagnostic::error(
                                "P0472",
                                e.range,
                                format!(
                                    "`{name}` is `{owner}`'s: minting it takes `item.mint-granted` under `[permissions] uses` in mod.toml"
                                ),
                            )
                            .help(format!(
                                "and `{owner}` names this mod in its `data/declarations/mint_grants.ron`"
                            ))
                            .in_file(file),
                        );
                    }
                    true
                });
            }
        }

        if self.check_only || diagnostics.iter().any(Diagnostic::is_error) {
            self.sweep(build_no);
            if self.check_only && self.keep_analysis {
                self.analysis = Some(Arc::new(Analysis {
                    mod_id: mod_id.to_string(),
                    files: parsed,
                    own_files,
                    components,
                    prelude,
                    assets: self.assets.clone(),
                    amounts,
                    bodies,
                    screens: self
                        .screens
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
            if let Some(u) = components.get_mut(*ci).and_then(|c| c.upgrade.as_mut()) {
                u.old_fields
                    .retain(|(n, t)| !matches!(t, patina_sema::Ty::Enum(_)) || reads.contains(n));
                u.reads = reads;
            }
        }

        // From here on the components are the mod's own: a dependency's go to the
        // backend apart, as what the mod calls through the host [X4; rung 13].
        let foreign = components.split_off(own_components);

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
        let mut names = patina_ir::lower::Names::of(&prelude, &components, &amounts);
        // And the dependencies' components after the mod's own, as the checker numbers
        // them: a search for one names it [ladder-on-base C3].
        names
            .components
            .extend(foreign.iter().map(|c| c.name.clone()));
        // The asset settings the backend keeps as their dense ids until code reads
        // one (criterion 4's C05).
        names.kept_assets = self.backend.kept_asset_types();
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
            // A thing in a list kept across a wait, or in a component's var, is
            // kept past the tick too [C19; lang-core-2].
            let kept = bodies.iter().any(|(ci, which, body, _)| {
                matches!(which, BodyRef::Fn(fi) if components[*ci].fns[*fi].waits)
                    && body.locals.iter().any(|l| thing(l.ty))
            }) || components
                .iter()
                .any(|c| c.vars.iter().any(|v| thing(v.ty)));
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
            let own_offers_searched = components
                .iter()
                .any(|c| c.is_block() && c.offers.iter().any(|(t, _)| searched.contains(t)));
            // A thing asked the block it is (`thing.block`) needs its cell [X5].
            let mut blocks_asked = false;
            for (_, _, body, _) in &bodies {
                patina_sema::thir::walk(&body.stmts, &mut |n| {
                    if let Node::Expr(e) = n
                        && let ExprKind::ThingBlock(_) = &e.kind
                    {
                        blocks_asked = true;
                    }
                    true
                });
            }
            names.wide_things = kept || own_offers_searched || blocks_asked;
        }
        // The callees whose guard reads a caller's frame table, so a call on
        // another entity passes it them.
        names.framed_guards = access
            .iter()
            .filter(|(_, a)| a.guard_reads_frames())
            .filter_map(|((ci, which), _)| match which {
                BodyRef::Fn(fi) => Some(components[*ci].fns[*fi].qualified.clone()),
                _ => None,
            })
            .collect();
        // Where each component's state is kept, when the host wakes a paused call
        // on a change to a part: a `wait until` that reads only that state is
        // rechecked only when it changes [I5]. Without it, every tick, as before.
        if self.backend.resolved.task_watch_same_tick {
            names.watch_parts =
                patina_manifold::decls::watch_parts(prelude.key_ns(mod_id), &components);
        }
        // Text for each reader: a text value is the engine's message, its key and
        // arguments, translated on the reader's machine [C11; screens-text-1].
        names.text = self.backend.text_form(mod_id);
        // Code that waits for an event: a race that resolves drops the events its
        // calls paused on [I4c]. Without one, every body is as it was.
        names.event_waits = bodies.iter().any(|(_, _, body, _)| {
            use patina_sema::thir::{ExprKind, Node, Trigger, WaitKind};
            let mut found = false;
            patina_sema::thir::walk(&body.stmts, &mut |n| {
                if let Node::Expr(e) = n
                    && let ExprKind::Wait(w) = &e.kind
                {
                    found |= match &w.kind {
                        WaitKind::Event(_) | WaitKind::Fill(_) => true,
                        WaitKind::First(arms) => {
                            arms.iter().any(|a| matches!(a.trigger, Trigger::Event(_)))
                        }
                        _ => false,
                    };
                }
                !found
            });
            found
        });
        // A mod's own generic functions: a copy for each struct type its calls give
        // one, and the function itself left out when nothing calls it as itself
        // [X3; generics per type]. A mod with none has none.
        let (copies, left_out) = if diagnostics.iter().any(Diagnostic::is_error) {
            (Vec::new(), Vec::new())
        } else {
            copies_of(&components, &prelude, &bodies)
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
                frame::layout(&components[*ci])
            });
            let resumable = matches!(which, BodyRef::Fn(fi) if components[*ci].fns[*fi].waits);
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
                effects.push(patina_ir::EffectRecord {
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
            predictable: &predictable_fns,
            mod_id,
            key_ns: prelude.key_ns(mod_id),
            files,
            components: &components,
            bodies: lowered
                .iter()
                .map(|(c, h, l)| (*c, *h, l.as_ref()))
                .collect(),
            persist: &persist,
            drafts: declared_drafts,
            uses: &self.uses,
            manifest: self.manifest.as_deref(),
            amounts: &amounts,
            amount_owners: &amount_owners,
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
            realm_listed: patina_sema::data::realm_listed(&self.data),
            memory_types: self.assets.memory_types(),
            data_texts: &data_texts,
            data: &self.data,
            player_frame_kept: ledger_before
                .newest(patina_manifold::tasks::PLAYER_FRAME_ROW)
                .is_some(),
            niche_carries,
        };
        match self.backend.link(&input) {
            Ok(mut linked) => {
                // A release that keeps the run's player at a paused task's bottom
                // says so in the ledger: every later release keeps reading it
                // there [B6; the owner's Q36, 2026-12-05].
                if linked.player_frame {
                    let _ = ledger.record(patina_manifold::tasks::PLAYER_FRAME_ROW, "frame", "-");
                }
                // What the save does to the running game [O5].
                let names = CheckCx {
                    components: &components,
                    prelude: &prelude,
                    assets: &self.assets,
                    amounts: &amounts,
                };
                // What its components offer to other mods: a trait that is `pub`,
                // its own or a dependency's.
                let offered: Vec<String> = components
                    .iter()
                    .filter(|c| c.is_component())
                    .flat_map(|c| {
                        let prelude = &prelude;
                        c.offers.iter().filter_map(move |(t, _)| {
                            let name = &prelude.traits.get(*t as usize)?.name;
                            (prelude.is_foreign(name) || prelude.publics.contains(name)).then(
                                || format!("{}:{name}", patina_manifold::decls::snake(&c.name)),
                            )
                        })
                    })
                    .collect();
                let after = ReloadShape::of(
                    &components,
                    &names,
                    &self.uses,
                    &amounts,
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
                // The vars each component's `upgrade` sets: theirs to carry over.
                let mut upgraded: BTreeMap<String, std::collections::BTreeSet<String>> =
                    BTreeMap::new();
                for (ci, which, body, _) in &bodies {
                    if !matches!(which, BodyRef::Upgrade) {
                        continue;
                    }
                    let c = &components[*ci];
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
                    &components,
                    &names,
                    &amount_ranges,
                    &upgraded,
                    reload::Live::of(&self.backend.bundle.description.features),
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
