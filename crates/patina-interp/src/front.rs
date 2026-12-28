//! Source text to lowered functions, with no backend and no engine: the real parser,
//! item pass, checker, wait-placement rule and lowering, in the order the database
//! runs them (`patina-db`'s `Db::build`), against a host prelude's text the caller
//! gives ([`Front::new`]).
//!
//! The host's checker rules come with it ([`Front::new`]'s dialect): its rules over
//! the mod's signatures and the bodies they make. What it leaves out is the rest of
//! what only a database and a backend run: the host's rules over every body (the
//! predicted pass, which reads the host's description of each binding) and persist
//! versions: an `upgrade` reads the old fields a build gives it
//! ([`Front::with_upgrade_reads`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use patina_host::BindingId;
use patina_ir::frame::{self, FrameLayout};
use patina_ir::lower::{Lowered, lower_body};
use patina_ir::{Module, runtime};
use patina_sema::dialect::{Dialect, MadeIn, ModSigs};
use patina_sema::limits::Limits;
use patina_sema::prelude::EnumSig;
use patina_sema::surface::SurfaceProfile;
use patina_sema::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt};
use patina_sema::{
    Assets, BodySyntax, CheckCx, Diagnostic, HostPrelude, ItemCx, Ty, TypedBody, UnitSig,
    check_body, file_items,
};
use patina_syntax::{LineIndex, TextRange, ast, parse_file};

/// The front end over one host's prelude: every script it checks sees the host's
/// declarations from that text, as a backend's prelude gives them to the database.
/// A test makes one from its host's prelude (Manifold's, with its fail codes in
/// place) and checks any number of scripts with it.
#[derive(Clone)]
pub struct Front {
    prelude: String,
    surface: SurfaceProfile,
    dialect: Arc<dyn Dialect>,
    /// The assets a script [`Front::check`] checks may name.
    assets: Assets,
    /// What the host's backend can't carry, which the checker refuses where it is
    /// written ([`patina_sema::limits`]).
    limits: Limits,
    /// What each unit's `upgrade(old)` may read, by unit: the old fields a build
    /// found in its shape ledger ([`Front::with_upgrade_reads`]).
    upgrade_reads: UpgradeReads,
    /// Which of the host's bindings code that computes only may call, as the
    /// host's backend says ([`Front::with_reads`]).
    reads: Vec<(BindingId, bool)>,
}

/// What a build found in its shape ledger for the `upgrade(old)`s of a script, which
/// the front end, reading no ledger, is given ([`Front::with_upgrade_reads`]).
#[derive(Clone, Debug, Default)]
pub struct UpgradeReads {
    /// Each unit's old fields, by the unit's name.
    fields: BTreeMap<String, Vec<(String, Ty)>>,
    /// The enums as older releases saved them (`Weather as saved`), which the build
    /// numbered after the script's own.
    enums: Vec<EnumSig>,
}

impl UpgradeReads {
    /// What a build of `units` found, the enums it read as saved `enums`.
    pub fn of(enums: Vec<EnumSig>, units: &[UnitSig]) -> UpgradeReads {
        UpgradeReads {
            fields: (units.iter())
                .filter_map(|u| Some((u.name.clone(), u.upgrade.as_ref()?.old_fields.clone())))
                .collect(),
            enums,
        }
    }
}

impl std::fmt::Debug for Front {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Front")
            .field("prelude", &self.prelude.len())
            .field("surface", &self.surface)
            .field("dialect", &self.dialect.profile().name)
            .finish()
    }
}

impl Front {
    /// The front end over the host prelude `prelude_text`: Patina source of `host`
    /// items, as the host bundle ships it, with scripts written in the host's words
    /// `surface` (its bundle's surface profile) and checked by its rules `dialect`
    /// (`patina_sema::dialect::DataOnlyDialect` for a host with none).
    pub fn new(
        prelude_text: impl Into<String>,
        surface: SurfaceProfile,
        dialect: Arc<dyn Dialect>,
    ) -> Self {
        debug_assert_eq!(
            patina_sema::dialect::check_codes(&*dialect),
            Ok(()),
            "a host declares its own codes, once each"
        );
        Front {
            prelude: prelude_text.into(),
            surface,
            dialect,
            assets: Assets::default(),
            limits: Limits::default(),
            upgrade_reads: UpgradeReads::default(),
            reads: Vec::new(),
        }
    }

    /// This front end, letting code that computes only call what the host's
    /// backend says reads (`prelude`, the backend's own, read from the same text):
    /// without it every host member counts as a change, as no backend has said
    /// otherwise, where the build lets a struct's function ask the host's `store`.
    pub fn with_reads(mut self, prelude: &HostPrelude) -> Self {
        self.reads = prelude.all_members().map(|m| (m.id, m.reads)).collect();
        self
    }

    /// This front end, giving each unit's `upgrade(old)` the old fields `reads`
    /// names for it: what a build of the same script found in its shape ledger
    /// (`patina_sema::UpgradeSig::old_fields`). The front end reads no ledger of its
    /// own, so without them every `old.…` is a var no release saved.
    pub fn with_upgrade_reads(mut self, reads: UpgradeReads) -> Self {
        self.upgrade_reads = reads;
        self
    }

    /// This front end, refusing what the host's backend can't carry as its build
    /// does: the limits the backend's prelude gives the checker
    /// (`patina_link::generic::GenericBackend::limits` for a data-only host).
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// This front end, with the assets a script [`Front::check`] checks may name:
    /// one `kind key` a line, in the host's asset kinds.
    pub fn with_assets(mut self, assets: &str) -> Self {
        self.assets = Assets::parse(assets);
        self
    }

    /// The prelude's text, as given.
    pub fn prelude_text(&self) -> &str {
        &self.prelude
    }

    /// Check and lower one script. Panics with the diagnostics if any is an error.
    pub fn compile(&self, src: &str) -> Compiled {
        let c = self.check(src);
        match c.compiled {
            Some(m) => m,
            None => panic!(
                "the script has errors:
{}",
                render(src, &c.diagnostics)
            ),
        }
    }

    /// The diagnostics of one script (errors and warnings), in source order.
    pub fn diagnostics(&self, src: &str) -> Vec<Diagnostic> {
        self.check(src).diagnostics
    }

    /// Check one script and, when it has no error, lower every body. The script may
    /// name the assets given to [`Front::with_assets`].
    pub fn check(&self, src: &str) -> Checked {
        self.check_with(src, &self.assets)
    }

    /// [`Front::check`], with the assets the script may name.
    pub fn check_with(&self, src: &str, assets: &Assets) -> Checked {
        self.typed(src, assets).lower()
    }

    /// A script through the front end's stages only: the parser, the items and the
    /// checker; not yet lowered.
    pub fn typed(&self, src: &str, assets: &Assets) -> Typed {
        let (mut prelude, prelude_diags) = patina_sema::prelude::read(&self.prelude, &self.surface);
        assert!(
            prelude_diags.iter().all(|d| !d.is_error()),
            "the prelude: {prelude_diags:?}"
        );
        prelude.limits = self.limits.clone();
        for (id, r) in &self.reads {
            prelude.set_reads(*id, *r);
        }
        typed(prelude, &*self.dialect, src, assets, &self.upgrade_reads)
    }
}

/// A body as it was checked and lowered.
pub struct Body {
    pub qualified: String,
    /// The unit's (or holder's) index.
    pub unit: usize,
    pub typed: TypedBody,
    pub lowered: Lowered,
    /// It waits: it takes a mode last and gives a status first.
    pub resumable: bool,
}

/// A mod, checked and lowered.
pub struct Compiled {
    /// Every lowered body, with the runtime's own functions that need no host
    /// (`str_eq`, `int_to_str`). `patina.rt.alloc` is left to the host, so a test's
    /// host owns the heap.
    pub module: Module,
    pub units: Vec<UnitSig>,
    pub layouts: Vec<FrameLayout>,
    pub bodies: Vec<Body>,
    pub prelude: HostPrelude,
    pub src: String,
}

impl Compiled {
    pub fn body(&self, qualified: &str) -> &Body {
        self.bodies
            .iter()
            .find(|b| b.qualified == qualified)
            .unwrap_or_else(|| {
                panic!(
                    "no body `{qualified}`; there are {:?}",
                    self.bodies.iter().map(|b| &b.qualified).collect::<Vec<_>>()
                )
            })
    }

    /// The PIR of one body, printed.
    pub fn pir(&self, qualified: &str) -> String {
        patina_ir::print::function(&self.body(qualified).lowered.function)
    }

    pub fn unit(&self, name: &str) -> usize {
        self.units
            .iter()
            .position(|c| c.name == name && c.is_attached())
            .unwrap_or_else(|| panic!("no unit `{name}`"))
    }
}

/// What the checker and the wait-placement rule said, and the bodies when nothing
/// was an error.
pub struct Checked {
    pub diagnostics: Vec<Diagnostic>,
    pub compiled: Option<Compiled>,
}

/// Each diagnostic as `line:col code message`.
pub fn render(src: &str, diags: &[Diagnostic]) -> String {
    let index = LineIndex::new(src);
    diags
        .iter()
        .map(|d| {
            let at = index.line_col(d.range.start);
            format!("{}:{} {} {}\n", at.line, at.col, d.code, d.message)
        })
        .collect()
}

/// The body of a handler whose code waits: it starts the function its code became
/// (`patina-db`'s `starter`).
fn starter(ci: usize, comp: &UnitSig, hi: usize, fi: usize, hs: ast::Handler<'_>) -> TypedBody {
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
    let args = params
        .iter()
        .zip(&h.params)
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
        ret: Ty::Unit,
        fails: None,
        stmts: vec![Stmt::Expr(Expr {
            kind: ExprKind::Start {
                unit: ci as u16,
                func: fi,
                qualified: f.qualified.clone(),
                args,
                params: h.params.iter().map(|p| p.ty).collect(),
            },
            ty: Ty::Task,
            range,
        })],
        range,
        header: TextRange::new(start, range.start.max(start)),
    }
}

/// A script through the front end only: parsed and checked, not yet lowered.
pub struct Typed {
    pub src: String,
    pub diagnostics: Vec<Diagnostic>,
    pub units: Vec<UnitSig>,
    pub prelude: HostPrelude,
    pub conserved: Vec<String>,
    /// Each body: its unit, the typed body, whether it waits.
    pub bodies: Vec<(usize, TypedBody, bool)>,
}

/// The front end's stages over the host prelude `prelude_text`: the parser, the
/// items and the checker.
/// The path a lone script is checked at, as a file of its mod: a build that wants its
/// units named as the front end names them (a file's top-level code is the unit
/// `top of scripts/t.pta`) builds the script at this path.
pub const FILE: &str = "scripts/t.pta";

/// A script through the front end's stages, against `prelude`: the host's prelude
/// as [`Front::typed`] reads it, with its limits and what reads.
fn typed(
    mut prelude: HostPrelude,
    dialect: &dyn Dialect,
    src: &str,
    assets: &Assets,
    upgrade_reads: &UpgradeReads,
) -> Typed {
    let parse = parse_file(src);
    let mut diagnostics: Vec<Diagnostic> = parse.errors.iter().map(Diagnostic::syntax).collect();
    // A mark is an interface's: the checker works out what one says (P0234).
    diagnostics.extend(patina_sema::interface::marks::in_scripts(&parse.tree));
    let conserved = patina_sema::items::conserved_of(&parse.tree, prelude.words());
    prelude.conserved_names = conserved.clone();
    for (_, d) in patina_sema::prelude::declare_types(&mut prelude, &[(FILE, &parse.tree)]) {
        diagnostics.push(d);
    }
    let items = file_items(
        FILE,
        &parse.tree,
        &ItemCx {
            prelude: &prelude,
            assets,
            src,
            conserved: &conserved,
            file: "",
            dialect,
        },
    );
    diagnostics.extend(items.diagnostics.iter().cloned());
    let conserved_ranges: Vec<(String, TextRange, String)> = items
        .conserved
        .iter()
        .map(|a| (a.name.clone(), a.name_range, FILE.to_string()))
        .collect();
    // Each unit's key, as a build keys it in the mod's namespace (here the one a
    // lone script's mod has, `game`): what `self` passed where a trait the unit
    // offers is wanted names [the owner's decision, 2026-12-05].
    for u in &items.units {
        let key = format!("game:{}", patina_sema::items::snake(&u.name));
        prelude.unit_keys.insert(u.name.clone(), key);
    }
    let mut units: Vec<UnitSig> = items.units.clone();
    // The mod-wide passes, in the database's order (`Db::build`).
    for (_, d) in patina_sema::items::glue_targets(&prelude, &mut units) {
        diagnostics.push(d);
    }
    for (_, d) in patina_sema::items::unit_params(&prelude, &mut units) {
        diagnostics.push(d);
    }
    // What each unit leaves to its traits' defaults is its own function, with
    // the trait's code [X3].
    patina_sema::items::offered_defaults(&prelude, &mut units);
    for (_, d) in patina_sema::items::scope_events(&prelude, &mut units) {
        diagnostics.push(d);
    }
    // What another entity's code reads of a unit's vars is a function of that unit
    // [C3]; a call made on what a run has just spawned is one of its own [T1].
    patina_sema::items::remote_reads(&[&parse.tree], prelude.words(), &mut units);
    patina_sema::items::held_calls(&[(FILE, &parse.tree)], &prelude, &mut units);
    let files = [(FILE, src, &parse.tree)];
    for (_, d) in
        patina_sema::items::check_mod(&prelude, &units, &conserved_ranges, dialect, &files)
    {
        diagnostics.push(d);
    }
    // The host's rules over the mod's signatures (Manifold's: the brain files the
    // assets carry, against the script, so each unit learns its hooks [H2]).
    let mut memory = dialect.new_memory();
    dialect.mod_signatures(
        &mut ModSigs::new(&prelude, assets, &mut units, &[], &mut memory),
        &mut diagnostics,
    );
    patina_sema::items::placed_things(&prelude, &mut units);
    for (_, d) in patina_sema::items::event_values(&prelude, &mut units) {
        diagnostics.push(d);
    }
    // Which functions wait, through a handle too, as the database works it out
    // ([`patina_sema::waits::settle`]).
    patina_sema::waits::settle(&mut units, |units, ci, fi| {
        let file = |_: &str| ast::SourceFile::cast(&parse.tree);
        let syntax = patina_sema::runs::fn_syntax(&units[ci], fi, prelude.words(), file)?;
        let cx = CheckCx {
            units,
            prelude: &prelude,
            assets,
            conserved: &conserved,
            dialect,
        };
        Some(check_body(cx, ci, syntax).body)
    });
    patina_sema::items::waiting_timers(&mut units);
    for (_, d) in patina_sema::items::trait_waits(&prelude, &units) {
        diagnostics.push(d);
    }
    prelude.enums.extend(upgrade_reads.enums.iter().cloned());
    for c in &mut units {
        if let (Some(u), Some(reads)) = (&mut c.upgrade, upgrade_reads.fields.get(&c.name)) {
            u.old_fields = reads.clone();
        }
    }

    let mut bodies: Vec<(usize, TypedBody, bool)> = Vec::new();
    let sf = ast::SourceFile::cast(&parse.tree).expect("a source file");
    let cx = CheckCx {
        units: &units,
        prelude: &prelude,
        assets,
        conserved: &conserved,
        dialect,
    };
    for (ci, comp) in units.iter().enumerate() {
        let Some(members) = patina_sema::runs::members_of(sf, prelude.words(), comp) else {
            continue;
        };
        let mut todo: Vec<(BodySyntax<'_>, bool)> = Vec::new();
        for (hi, h) in comp.handlers.iter().enumerate() {
            let Some(ast::Member::Handler(hs)) = members.get(h.member_index).copied() else {
                continue;
            };
            let waits = comp
                .fns
                .iter()
                .position(|f| f.of_handler == Some(hi) && (f.waits || f.timer.is_some()));
            match waits {
                // A timer's code [T5] is a function its timer runs.
                Some(fi) if comp.fns[fi].timer.is_some() => {
                    todo.push((BodySyntax::HandlerFn(fi, hs), false));
                    // Code that waits is a task the run starts [T5].
                    let body = patina_sema::items::timer_body_name(&h.qualified);
                    if let Some(bi) = comp.fns.iter().position(|f| f.qualified == body) {
                        todo.push((BodySyntax::HandlerFn(bi, hs), true));
                    }
                }
                Some(fi) => {
                    todo.push((BodySyntax::HandlerFn(fi, hs), true));
                    bodies.push((ci, starter(ci, comp, hi, fi, hs), false));
                }
                None => todo.push((BodySyntax::Handler(hi, hs), false)),
            }
        }
        for (fi, f) in comp.fns.iter().enumerate() {
            // A held call's function, and what reads or changes a `pub var` for
            // another unit: bodies the core makes, as the build does [C3].
            if let Some(call) = &f.held {
                if let Some(body) = patina_sema::made::held(ci, comp, fi, call, &units, &prelude) {
                    bodies.push((ci, body, false));
                }
                continue;
            }
            if let Some(got) = f.getter {
                bodies.push((ci, patina_sema::made::getter(ci, comp, fi, got), false));
                continue;
            }
            if let Some(d) = &f.default_of {
                // The trait's own function: the script declares the trait.
                let fs = sf
                    .traits()
                    .find(|t| t.name().is_some_and(|n| n.text == d.trait_name))
                    .and_then(|t| {
                        t.fns()
                            .find(|x| x.name().is_some_and(|n| n.text == d.function))
                    });
                if let Some(fs) = fs {
                    todo.push((BodySyntax::Fn(fi, fs), f.waits));
                }
                continue;
            }
            if let Some(ast::Member::Fn(fs)) = members.get(f.member_index).copied() {
                todo.push((BodySyntax::Fn(fi, fs), f.waits));
            }
        }
        for (syntax, resumable) in todo {
            let checked = check_body(cx, ci, syntax);
            diagnostics.extend(checked.diagnostics);
            bodies.push((ci, checked.body, resumable));
        }
        // The unit's `upgrade`, checked and lowered as the build does: a runner
        // that keeps older copies calls it (`<Unit>.upgrade`).
        if let Some(u) = &comp.upgrade
            && let Some(ast::Member::Upgrade(us)) = members.get(u.member_index).copied()
        {
            let checked = check_body(cx, ci, BodySyntax::Upgrade(us));
            diagnostics.extend(checked.diagnostics);
            bodies.push((ci, checked.body, false));
        }
    }
    // The bodies the host's rules make of the checked ones (Manifold's: what the
    // compiler makes for a target a brain names that is a setting or a `var` [H2]).
    let made = {
        let seen: Vec<(usize, patina_sema::BodyRef, &TypedBody)> = bodies
            .iter()
            .map(|(ci, body, _)| (*ci, body_ref(&units[*ci], body), body))
            .collect();
        dialect.made_bodies(&MadeIn {
            prelude: &prelude,
            units: &units,
            bodies: &seen,
        })
    };
    for (ci, _, body) in made {
        bodies.push((ci, body, false));
    }
    // A struct's functions compute only, and so does what a trait's function that
    // doesn't act promises [H3; rung 13], as the database checks them.
    {
        let purity_in: Vec<patina_sema::purity::BodyIn<'_>> = bodies
            .iter()
            .filter_map(|(ci, body, _)| match body_ref(&units[*ci], body) {
                patina_sema::BodyRef::Fn(fi) => Some(patina_sema::purity::BodyIn {
                    unit: *ci,
                    func: fi,
                    body,
                    file: FILE,
                }),
                _ => None,
            })
            .collect();
        let remote = patina_sema::purity::Remote {
            deps: &[],
            in_read: false,
        };
        let purity = patina_sema::purity::Purity::of(&units, &prelude, &purity_in, remote);
        let texts = BTreeMap::from([(FILE.to_string(), src.to_string())]);
        diagnostics.extend(patina_sema::purity::check_structs(
            &purity, &units, &prelude, &texts,
        ));
    }
    Typed {
        src: src.to_string(),
        diagnostics,
        units,
        prelude,
        conserved,
        bodies,
    }
}

impl Typed {
    /// The stages `patina-ir` has: where a wait may stand (P0811), then, when the
    /// script has no error, the lowering of every body.
    pub fn lower(self) -> Checked {
        let Typed {
            src,
            mut diagnostics,
            units,
            prelude,
            conserved,
            bodies,
        } = self;
        let src = src.as_str();
        // A wait stands on a line of its own [M2].
        for (_, body, _) in &bodies {
            if let Some(r) = patina_ir::suspend::misplaced_site(&body.stmts) {
                diagnostics.push(Diagnostic::error(
                    "P0811",
                    r,
                    "this waits in the middle of an expression",
                ));
            }
        }
        diagnostics.sort_by_key(|d| d.range.start);
        if diagnostics.iter().any(Diagnostic::is_error) {
            return Checked {
                diagnostics,
                compiled: None,
            };
        }
        lower_all(src, diagnostics, units, prelude, conserved, bodies)
    }
}

fn lower_all(
    src: &str,
    diagnostics: Vec<Diagnostic>,
    units: Vec<UnitSig>,
    prelude: HostPrelude,
    conserved: Vec<String>,
    bodies: Vec<(usize, TypedBody, bool)>,
) -> Checked {
    let index = LineIndex::new(src);
    let mut names = patina_ir::lower::Names::of(&prelude, &units, &conserved);
    // As the database's build lowers it: a race that resolves drops the events its
    // calls paused on [I4c].
    names.event_waits = bodies
        .iter()
        .any(|(_, b, _)| patina_sema::thir::waits_for_event(&b.stmts));
    let layouts: Vec<FrameLayout> = units.iter().map(frame::layout).collect();
    let mut module = Module::new();
    // The one file, so a fault's site names it as a build's does (`scripts/t.pta:9`);
    // the interpreter writes no debug section, so its hash is never read.
    module.files.push(patina_ir::SourceFile {
        path: FILE.into(),
        sha256: [0; 32],
        library: false,
    });
    module.functions.extend(
        runtime::functions()
            .into_iter()
            .filter(|f| f.name == runtime::STR_EQ || f.name == runtime::INT_TO_STR),
    );
    module.functions.extend(patina_ir::maps::functions());
    module
        .functions
        .push(patina_ir::maps::share_frames(&layouts));
    module.functions.extend(patina_ir::lists::functions());
    module.functions.extend(patina_ir::strings::functions());
    let maths = patina_ir::maths::functions(&mut module);
    module.functions.extend(maths);
    // A mod's own generic functions: a copy for each struct type its calls give one
    // [X3; generics per type].
    let copies: Vec<(usize, TypedBody, bool)> = patina_sema::instances::all(
        &units,
        &prelude,
        bodies.iter().map(|(_, b, _)| b),
        &|c, f| {
            let q = &units[usize::from(c)].fns[f].qualified;
            bodies
                .iter()
                .find(|(ci, b, _)| *ci == usize::from(c) && b.qualified == *q)
                .map(|(_, b, _)| b)
        },
    )
    .into_iter()
    .map(|(r, b)| (usize::from(r.unit), b, false))
    .collect();
    let mut out = Vec::new();
    for (ci, typed, resumable) in bodies.into_iter().chain(copies) {
        let lowered = lower_body(&typed, &layouts[ci], &index, 0, resumable, &names);
        module.add_lowered(&lowered);
        out.push(Body {
            qualified: typed.qualified.clone(),
            unit: ci,
            typed,
            lowered,
            resumable,
        });
    }
    Checked {
        diagnostics,
        compiled: Some(Compiled {
            module,
            units,
            layouts,
            bodies: out,
            prelude,
            src: src.to_string(),
        }),
    }
}

/// Which body of `unit` checked body `body` is, as the database keys it: a function
/// by its name, a handler by its own.
fn body_ref(unit: &UnitSig, body: &TypedBody) -> patina_sema::BodyRef {
    use patina_sema::BodyRef;
    if let Some(fi) = unit.fns.iter().position(|f| f.qualified == body.qualified) {
        return BodyRef::Fn(fi);
    }
    match unit
        .handlers
        .iter()
        .position(|h| h.qualified == body.qualified)
    {
        Some(hi) => BodyRef::Handler(hi),
        None => BodyRef::Upgrade,
    }
}
