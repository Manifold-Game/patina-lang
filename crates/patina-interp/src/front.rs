//! Source text to lowered functions, with no backend and no engine: the real parser,
//! item pass, checker, wait-placement rule and lowering, in the order the database
//! runs them (`patina-db`'s `Db::build`), against a host prelude's text the caller
//! gives ([`Front::new`]).
//!
//! What it leaves out is what only a backend knows: the predicted pass (which reads
//! the host's description of each binding), persist versions and `upgrade` bodies.

use patina_ir::frame::{self, FrameLayout};
use patina_ir::lower::{Lowered, lower_body};
use patina_ir::{Module, runtime};
use patina_sema::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt};
use patina_sema::{
    Assets, BodySyntax, CheckCx, ComponentSig, Diagnostic, HostPrelude, ItemCx, Ty, TypedBody,
    check_body, file_items,
};
use patina_syntax::{LineIndex, TextRange, ast, parse_file};

/// The front end over one host's prelude: every script it checks sees the host's
/// declarations from that text, as a backend's prelude gives them to the database.
/// A test makes one from its host's prelude (Manifold's, with its fail codes in
/// place) and checks any number of scripts with it.
#[derive(Clone, Debug)]
pub struct Front {
    prelude: String,
}

impl Front {
    /// The front end over the host prelude `prelude_text`: Patina source of `host`
    /// items, as the host bundle ships it.
    pub fn new(prelude_text: impl Into<String>) -> Self {
        Front {
            prelude: prelude_text.into(),
        }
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
    /// name the assets of [`ASSETS`].
    pub fn check(&self, src: &str) -> Checked {
        self.check_with(src, &Assets::parse(ASSETS))
    }

    /// [`Front::check`], with the assets the script may name.
    pub fn check_with(&self, src: &str, assets: &Assets) -> Checked {
        self.typed(src, assets).lower()
    }

    /// A script through the front end's stages only: the parser, the items and the
    /// checker; not yet lowered.
    pub fn typed(&self, src: &str, assets: &Assets) -> Typed {
        typed(&self.prelude, src, assets)
    }
}

/// The assets a test's script may name: one `kind key` a line.
pub const ASSETS: &str = "action test:act\nitem test:key\nsound test:thud\ntag test:tag/marked\n";

/// A body as it was checked and lowered.
pub struct Body {
    pub qualified: String,
    /// The component's (or holder's) index.
    pub component: usize,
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
    pub components: Vec<ComponentSig>,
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

    pub fn component(&self, name: &str) -> usize {
        self.components
            .iter()
            .position(|c| c.name == name && c.is_component())
            .unwrap_or_else(|| panic!("no component `{name}`"))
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
fn starter(
    ci: usize,
    comp: &ComponentSig,
    hi: usize,
    fi: usize,
    hs: ast::Handler<'_>,
) -> TypedBody {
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
        component: comp.name.clone(),
        component_index: ci as u16,
        kind: BodyKind::Handler,
        event: h.event.clone(),
        locals,
        params,
        ret: Ty::Unit,
        fails: None,
        stmts: vec![Stmt::Expr(Expr {
            kind: ExprKind::Start {
                component: ci as u16,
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
    pub components: Vec<ComponentSig>,
    pub prelude: HostPrelude,
    pub amounts: Vec<String>,
    /// Each body: its component, the typed body, whether it waits.
    pub bodies: Vec<(usize, TypedBody, bool)>,
}

/// The front end's stages over the host prelude `prelude_text`: the parser, the
/// items and the checker.
fn typed(prelude_text: &str, src: &str, assets: &Assets) -> Typed {
    const FILE: &str = "scripts/t.pta";
    let (mut prelude, prelude_diags) = patina_sema::prelude::read(prelude_text);
    assert!(
        prelude_diags.iter().all(|d| !d.is_error()),
        "the prelude: {prelude_diags:?}"
    );
    let parse = parse_file(src);
    let mut diagnostics: Vec<Diagnostic> = parse
        .errors
        .iter()
        .map(|e| Diagnostic::error(e.code, e.range, e.message.clone()))
        .collect();
    let amounts = patina_sema::items::amounts_of(&parse.tree);
    prelude.amount_names = amounts.clone();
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
            amounts: &amounts,
            file: "",
        },
    );
    diagnostics.extend(items.diagnostics.iter().cloned());
    let amount_ranges: Vec<(String, TextRange, String)> = items
        .amounts
        .iter()
        .map(|a| (a.name.clone(), a.name_range, FILE.to_string()))
        .collect();
    let mut components: Vec<ComponentSig> = items.components.clone();
    for (_, d) in patina_sema::items::component_params(&prelude, &mut components) {
        diagnostics.push(d);
    }
    for (_, d) in patina_sema::items::check_mod(&prelude, &components, &amount_ranges) {
        diagnostics.push(d);
    }
    // The brain files the assets carry, against the script: each component learns
    // its hooks [H2].
    for (_, d) in patina_sema::brains::check_mod(&prelude, assets, &mut components, &[]) {
        diagnostics.push(d);
    }
    patina_sema::items::mark_waits(&mut components);
    patina_sema::items::waiting_timers(&mut components);

    let mut bodies: Vec<(usize, TypedBody, bool)> = Vec::new();
    let sf = ast::SourceFile::cast(&parse.tree).expect("a source file");
    for (ci, comp) in components.iter().enumerate() {
        let named = |n: Option<&patina_syntax::SyntaxToken>| n.is_some_and(|n| n.text == comp.name);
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
            patina_sema::Holder::Extend(_) => sf
                .extends()
                .filter(|e| named(e.path().last().copied()))
                .flat_map(|e| e.members())
                .collect(),
            // The functions at the top of the file [D4].
            patina_sema::Holder::Free => sf.top_fns().map(ast::Member::Fn).collect(),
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
            if let Some(ast::Member::Fn(fs)) = members.get(f.member_index).copied() {
                todo.push((BodySyntax::Fn(fi, fs), f.waits));
            }
        }
        for (syntax, resumable) in todo {
            let checked = check_body(
                CheckCx {
                    components: &components,
                    prelude: &prelude,
                    assets,
                    amounts: &amounts,
                },
                ci,
                syntax,
            );
            diagnostics.extend(checked.diagnostics);
            bodies.push((ci, checked.body, resumable));
        }
    }
    // What the compiler makes for a target a brain names that is a setting or a
    // `var` [H2].
    for (ci, body) in patina_sema::brains::target_getters(&prelude, &components) {
        bodies.push((ci, body, false));
    }
    Typed {
        src: src.to_string(),
        diagnostics,
        components,
        prelude,
        amounts,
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
            components,
            prelude,
            amounts,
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
        lower_all(src, diagnostics, components, prelude, amounts, bodies)
    }
}

fn lower_all(
    src: &str,
    diagnostics: Vec<Diagnostic>,
    components: Vec<ComponentSig>,
    prelude: HostPrelude,
    amounts: Vec<String>,
    bodies: Vec<(usize, TypedBody, bool)>,
) -> Checked {
    let index = LineIndex::new(src);
    let names = patina_ir::lower::Names::of(&prelude, &components, &amounts);
    let layouts: Vec<FrameLayout> = components.iter().map(frame::layout).collect();
    let mut module = Module::new();
    module.functions.extend(
        runtime::functions()
            .into_iter()
            .filter(|f| f.name == runtime::STR_EQ || f.name == runtime::INT_TO_STR),
    );
    module.functions.extend(patina_ir::maps::functions());
    module.functions.extend(patina_ir::lists::functions());
    module.functions.extend(patina_ir::strings::functions());
    let maths = patina_ir::maths::functions(&mut module);
    module.functions.extend(maths);
    // A mod's own generic functions: a copy for each struct type its calls give one
    // [X3; generics per type].
    let copies: Vec<(usize, TypedBody, bool)> = patina_sema::instances::all(
        &components,
        &prelude,
        bodies.iter().map(|(_, b, _)| b),
        &|c, f| {
            let q = &components[usize::from(c)].fns[f].qualified;
            bodies
                .iter()
                .find(|(ci, b, _)| *ci == usize::from(c) && b.qualified == *q)
                .map(|(_, b, _)| b)
        },
    )
    .into_iter()
    .map(|(r, b)| (usize::from(r.component), b, false))
    .collect();
    let mut out = Vec::new();
    for (ci, typed, resumable) in bodies.into_iter().chain(copies) {
        let lowered = lower_body(&typed, &layouts[ci], &index, 0, resumable, &names);
        module.add_lowered(&lowered);
        out.push(Body {
            qualified: typed.qualified.clone(),
            component: ci,
            typed,
            lowered,
            resumable,
        });
    }
    Checked {
        diagnostics,
        compiled: Some(Compiled {
            module,
            components,
            layouts,
            bodies: out,
            prelude,
            src: src.to_string(),
        }),
    }
}
