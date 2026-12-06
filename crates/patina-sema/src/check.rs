//! Checking one body: names resolve (locals, parameters, the component's members, the
//! host), types are inferred from values and enforced, and the result is a
//! [`TypedBody`]. Inference is local and bidirectional: an expected type is pushed down
//! where it is known (a string literal is `text` where text is expected [C11]; a bare
//! `0` takes the unit the context wants [D18]).
//!
//! The checker recurses once per level of nesting, and code may nest 256 levels (call
//! K), on a stack of 1 MiB in a debug build, where a function's frame holds every
//! temporary it writes. So each kind of expression and statement has a function of
//! its own; diagnostics are built out of line ([`diag`]); the functions the checker
//! goes a level deeper from keep only what they need across the level, the looking-up
//! before and the building after being functions of their own; and values handed
//! from one of those to the next are boxed, since a value passed by value is copied
//! into the caller's frame once per call site. `tests/review_depth.rs` holds the
//! numbers.

// Boxed on purpose: see the module's note on the stack.
#![allow(clippy::boxed_local)]

use patina_syntax::ast::{self, Else, ElseExpr, ExprKind as AK, Stmt as AS};
use patina_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, TextRange};

use crate::diag::Diagnostic;
use crate::items::{Assets, Const, HandlerParam, Holder, ItemCx, UnitSig, asset, closest, literal};
use crate::kinds::KindClass;
use crate::prelude::{HostPrelude, MemberKind};
use crate::thir::{
    AmountOp, Arm, BinOp, BodyKind, EventWait, Expr, ExprKind, InterpPart, ListEdit, ListFn, Local,
    LocalId, MapAll, MapHome, MapOp, Node, Pat, Place, QueryOf, RaceArm, RangeKind, RoundMode,
    Stmt, StrOp, Trigger, TypedBody, UnOp, VecOp, VecWith, Wait, WaitKind,
};
use crate::ty::{Names, Ty};

pub struct Checked {
    pub body: TypedBody,
    pub diagnostics: Vec<Diagnostic>,
}

/// What a body is checked against: the mod's components, the host and the assets.
#[derive(Clone, Copy)]
pub struct CheckCx<'a> {
    pub components: &'a [UnitSig],
    pub prelude: &'a HostPrelude,
    pub assets: &'a Assets,
    /// The mod's amount types (`pub amount Coins`), by index.
    pub amounts: &'a [String],
    /// The host's checker rules ([`crate::dialect`]).
    pub dialect: &'a dyn crate::dialect::Dialect,
}

impl Names for CheckCx<'_> {
    fn host_type_name(&self, id: u16) -> String {
        self.prelude.type_name(id)
    }
    fn enum_name(&self, id: u16) -> String {
        self.prelude.enum_name(id)
    }
    fn component_name(&self, id: u16) -> String {
        self.components
            .get(id as usize)
            .map_or_else(|| "?".into(), |c| c.name.clone())
    }
    fn amount_name(&self, id: u16) -> String {
        self.amounts
            .get(id as usize)
            .cloned()
            .unwrap_or_else(|| "?".into())
    }
    fn trait_name(&self, id: u16) -> String {
        self.prelude.trait_name(id)
    }
    fn hidden(&self, ty: Ty) -> bool {
        self.prelude.hidden_payload(ty)
    }
    fn host_named(&self, name: &str) -> String {
        crate::diag::host_named(self.prelude.words().host(), name)
    }
}

/// The body to check: a handler or a function of component `component`.
pub enum BodySyntax<'a> {
    Handler(usize, ast::Handler<'a>),
    Fn(usize, ast::FnMember<'a>),
    /// The component's `upgrade(old)` [O5].
    Upgrade(ast::UpgradeMember<'a>),
    /// A handler whose code waits, checked as its own function (`fns[i]`), which
    /// the handler starts [M2].
    HandlerFn(usize, ast::Handler<'a>),
}

/// Check handler `handler` of component `component` (an index into `cx.components`).
///
/// The body alone: the caller runs the mod's own checks ([`crate::items::check_mod`]:
/// what `needs` and `with` name, the traits offered, keys that collide) once for
/// the mod, as both front ends do.
pub fn check_body(cx: CheckCx<'_>, component: usize, body: BodySyntax<'_>) -> Checked {
    let comp = &cx.components[component];
    let mut c = Cx {
        cx,
        component: comp,
        comp_index: component as u16,
        locals: Vec::new(),
        inits: Vec::new(),
        scopes: vec![Vec::new()],
        kept: Vec::new(),
        diags: Vec::new(),
        player_only: Vec::new(),
        ret: Ty::Unit,
        fails: None,
        kind: BodyKind::Handler,
        withs: Vec::new(),
        trait_withs: Vec::new(),
        copies: Vec::new(),
        continued: Vec::new(),
        computes: None,
        handling: false,
        whole_numbers: None,
        counting: None,
        starting: false,
        statement: false,
        depth: 0,
        in_defer: false,
        name_wants: None,
        old: None,
        old_ok: false,
        predicted: false,
        in_server: false,
        handler_fn: false,
        let_bound: Vec::new(),
        stmt_node: TextRange::default(),
        list_loops: Vec::new(),
        waiting_loops: Vec::new(),
        timer: false,
        broken: false,
        catch_up: false,
        pending: Vec::new(),
        closure: None,
        unwrapping: Vec::new(),
        closure_waits: false,
        loops: 0,
        server_loops: 0,
        map_ok: false,
        member_mod: None,
        taken: Vec::new(),
        task: None,
        cell: false,
        mask: false,
        cell_at: None,
        quiet: None,
        drag_refused: false,
        ticks_ok: false,
        fill_at: None,
        start_args: false,
        brush_fix: None,
    };
    // An `on every` timer's code [T5]: checked as the function it is, then given
    // its end (how long the interval is now).
    let timer = match &body {
        BodySyntax::HandlerFn(i, h) => comp.fns[*i].timer.map(|_| *h),
        _ => None,
    };
    c.timer = timer.is_some();
    // A handler of a placed thing's event (`on start_button.pressed`): which
    // setting's thing it hears.
    let source = match &body {
        BodySyntax::Handler(i, _) => comp.handlers[*i].source,
        _ => None,
    };
    // A one-line function's code is its `=>` value [T2, call I].
    let arrow = match &body {
        BodySyntax::Fn(_, f) if f.body().is_none() => f.arrow_value(),
        _ => None,
    };
    let (params_sig, block, keyword, syntax_range, qualified, event): (
        &[HandlerParam],
        _,
        _,
        _,
        String,
        String,
    ) = match body {
        BodySyntax::Handler(i, h) => {
            let sig = &comp.handlers[i];
            c.predicted = sig.predicted.is_some();
            c.broken = comp.is(KindClass::PerHandle) && sig.event == "broken";
            c.catch_up = sig.event == "catch_up";
            (
                &sig.params,
                h.body(),
                h.keyword().map(|k| k.range.start),
                h.range(),
                sig.qualified.clone(),
                sig.event.clone(),
            )
        }
        BodySyntax::Fn(i, f) => {
            let sig = &comp.fns[i];
            c.ret = sig.ret;
            c.fails = sig.fails;
            c.kind = BodyKind::Fn;
            if computes_only(comp.holder) && !sig.acts {
                c.computes = Some(sig.name.clone());
            }
            // A brush's per-position code: `cell`, and its `mask` [E3; brush-mask].
            c.cell = comp.is(KindClass::Tool) && (sig.name == "cell" || sig.name == "mask");
            c.mask = comp.is(KindClass::Tool) && sig.name == "mask";
            // s2's fix (`edit.set(at, b)` is `return b`) is `cell`'s: a mask gives a bool.
            if c.cell && !c.mask {
                c.cell_at = sig.params.first().map(|p| p.name.clone());
            }
            if comp.hooks.iter().any(|h| {
                h.shape == crate::brains::SlotShape::Task
                    && h.member == crate::brains::HookMember::Fn(i)
            }) {
                c.task = Some(sig.name.clone());
            }
            (
                &sig.params,
                f.body(),
                f.keyword().map(|k| k.range.start),
                f.range(),
                sig.qualified.clone(),
                String::new(),
            )
        }
        BodySyntax::HandlerFn(i, h) => {
            let sig = &comp.fns[i];
            c.kind = BodyKind::Fn;
            c.handler_fn = true;
            c.catch_up = sig
                .of_handler
                .is_some_and(|hi| comp.handlers[hi].event == "catch_up");
            (
                &sig.params,
                h.body(),
                h.keyword().map(|k| k.range.start),
                h.range(),
                sig.qualified.clone(),
                String::new(),
            )
        }
        BodySyntax::Upgrade(u) => {
            c.kind = BodyKind::Upgrade;
            c.old = comp.upgrade.as_ref().map(|s| s.old.clone());
            (
                &[][..],
                u.body(),
                u.keyword().map(|k| k.range.start),
                u.range(),
                format!("{}.upgrade", comp.name),
                String::new(),
            )
        }
    };
    let mut params = Vec::new();
    for p in params_sig {
        let id = c.declare(&p.name, p.ty, false, p.name_range, None);
        params.push(id);
        if p.held.is_some() {
            c.taken.push(id);
        }
        c.withs.push((id, p.with.clone(), p.with_at));
    }
    // A trait a parameter's `with` names (`on use(by: Entity with Freezable)`): the
    // thing on the entity that offers it, in a local of its own, declared after the
    // parameters (which are the body's first locals); the body is wrapped below, so
    // it runs only where the entity offers the trait [X3; trait-remainders].
    let mut trait_params: Vec<(LocalId, Ty, LocalId, u16)> = Vec::new();
    for (p, &id) in params_sig.iter().zip(&params) {
        for name in &p.with {
            if let Some(t) = c.with_trait(name) {
                let hidden = c.declare(
                    &format!("{}.{name}", p.name),
                    Ty::Thing(t),
                    false,
                    p.name_range,
                    None,
                );
                c.trait_withs.push((id, name.clone(), hidden, t));
                trait_params.push((id, p.ty, hidden, t));
            }
        }
    }
    // A timer whose code waits [T5]: its code is the task its run starts
    // (`<timer>#body`, checked as a function of its own), so the run only starts it.
    let waiting_timer = match &body {
        BodySyntax::HandlerFn(i, _) => comp.fns[*i].timer.and_then(|hi| {
            let timer = &comp.handlers[hi].qualified;
            let body = crate::items::timer_body_name(timer);
            let var = crate::items::timer_task_var(timer);
            Some((
                comp.fns.iter().position(|f| f.qualified == body)?,
                comp.vars.iter().position(|v| v.name == var)?,
            ))
        }),
        _ => None,
    };
    let stmts = match (waiting_timer, block, arrow) {
        (Some((f, var)), _, _) => c.timer_start(f, var, syntax_range),
        (None, Some(b), _) => c.block(b),
        (None, None, Some(v)) => c.arrow(v),
        (None, None, None) => Vec::new(),
    };
    let stmts = match timer {
        Some(h) => c.timer_run(h, stmts),
        None => stmts,
    };
    let stmts = match (source, params.first()) {
        (Some(setting), Some(from)) => {
            let mut all = vec![source_filter(comp, setting, *from, syntax_range)];
            all.extend(stmts);
            all
        }
        _ => stmts,
    };
    let stmts = trait_params
        .iter()
        .rev()
        .fold(stmts, |body, &(param, ty, hidden, t)| {
            vec![with_trait_stmt(
                param,
                ty,
                hidden,
                t,
                body,
                Vec::new(),
                syntax_range,
            )]
        });
    // Where the body's code is: its block, or a one-line function's value.
    let code = block.map(|b| b.range()).or(arrow.map(|v| v.range()));
    if c.kind == BodyKind::Fn && c.ret != Ty::Unit && !c.ret.is_error() && !leaves(&stmts) {
        let want = c.ret.a_named(&cx);
        // A body in `{ }` gives its result with `return`. One that ends with a
        // bare value says what it means: one error there, with the fix [O2].
        let bare = match stmts.last() {
            Some(Stmt::Expr(e)) if !matches!(e.ty, Ty::Unit | Ty::Error) => Some(e.range),
            _ => None,
        };
        match bare {
            Some(value) => {
                c.diags.retain(|d| !(d.code == "P0308" && d.range == value));
                c.diags.push(
                    Diagnostic::error(
                        "P0319",
                        value,
                        format!("this function must give back {want}"),
                    )
                    .help("a function's last value is given back with `return`")
                    .fix(
                        "Add return",
                        TextRange::empty(value.start),
                        "return ",
                    ),
                );
            }
            None => {
                let at = block.map_or(syntax_range, |b| TextRange::empty(b.range().end - 1));
                c.diags.push(match &c.task {
                    Some(name) => task_way_out(name, at),
                    None => Diagnostic::error(
                        "P0319",
                        at,
                        format!("this function must give back {want}"),
                    )
                    .help("end it with `return` and the value"),
                });
            }
        }
    }
    if c.kind == BodyKind::Handler {
        c.player_only_errors(&event);
    }
    if c.kind == BodyKind::Upgrade {
        upgrade_rules(&stmts, comp, &mut c.diags);
    }
    // The host's rules over the typed body (Manifold's block properties kept in
    // range [B2]), then the core's own flow rules.
    let typed = !c.diags.iter().any(|d| d.is_error());
    finish_body(
        cx,
        crate::dialect::BodyApi::new(
            comp,
            cx.prelude,
            &event,
            &params,
            &stmts,
            block.map(|b| b.syntax()).or(arrow.map(|v| v.0)),
            typed,
            &mut c.diags,
        ),
    );
    // Unique values [A6], on a body with no other error: what it holds is handed on
    // on every path, a look is only read, nothing is used once given.
    if typed {
        let found = crate::unique::check(
            cx,
            &crate::unique::BodyIn {
                component: comp,
                kind: c.kind,
                qualified: &qualified,
                locals: &c.locals,
                params: &params,
                stmts: &stmts,
                range: code.unwrap_or(syntax_range),
                code: block.map(|b| b.syntax()).or(arrow.map(|v| v.0)),
            },
        );
        c.diags.extend(found);
    }
    let header_start = keyword.unwrap_or(syntax_range.start);
    let header_end = code.map_or(syntax_range.end, |r| r.start);
    Checked {
        body: TypedBody {
            qualified,
            component: comp.name.clone(),
            component_index: component as u16,
            kind: c.kind,
            event,
            locals: c.locals,
            params,
            ret: c.ret,
            fails: c.fails,
            stmts,
            range: code.unwrap_or(syntax_range),
            header: TextRange::new(header_start, header_end.max(header_start)),
        },
        diagnostics: c.diags,
    }
}

/// The host's [`crate::dialect::Dialect::finish_body`], at the body's end: a leaf
/// of its own, so the host's rules cost the checker's descent no stack.
#[inline(never)]
fn finish_body(cx: CheckCx<'_>, mut api: crate::dialect::BodyApi<'_>) {
    cx.dialect.finish_body(&mut api);
}

/// The old entry point: check handler `handler` of `component`, alone in its mod.
pub fn check_handler(
    component: &UnitSig,
    handler: &crate::items::HandlerSig,
    syntax: ast::Handler<'_>,
    prelude: &HostPrelude,
) -> Checked {
    let components = std::slice::from_ref(component);
    let assets = Assets::default();
    let i = component
        .handlers
        .iter()
        .position(|h| h.qualified == handler.qualified)
        .unwrap_or(0);
    let mut checked = check_body(
        CheckCx {
            components,
            prelude,
            assets: &assets,
            amounts: &[],
            dialect: crate::dialect::data_only(),
        },
        0,
        BodySyntax::Handler(i, syntax),
    );
    // The mod's own checks, for a mod of this one component: with its first
    // handler, so that checking each handler says them once.
    if i == 0 {
        let mut own: Vec<Diagnostic> = crate::items::check_mod(prelude, components, &[])
            .into_iter()
            .map(|(_, d)| d)
            .collect();
        own.append(&mut checked.diagnostics);
        checked.diagnostics = own;
    }
    checked
}

struct Cx<'a> {
    cx: CheckCx<'a>,
    component: &'a UnitSig,
    comp_index: u16,
    locals: Vec<Local>,
    /// Each local's starting value, for tracing a value back to a setting.
    inits: Vec<Option<Expr>>,
    scopes: Vec<Vec<(String, LocalId)>>,
    /// The closures `let`s keep, by the local that names them: compiled where each
    /// is used, with the names of the place it was written [T2; lang-core-1].
    kept: Vec<(LocalId, Kept)>,
    diags: Vec<Diagnostic>,
    /// Uses of members only players have on an unfiltered `Entity` parameter: the
    /// parameter, the member and whether it was called.
    player_only: Vec<(LocalId, String, bool)>,
    ret: Ty,
    /// What the body fails with, when it can [A1].
    fails: Option<Ty>,
    kind: BodyKind,
    /// Each parameter's `with` components and where a `with` clause would go.
    withs: Vec<(LocalId, Vec<String>, u32)>,
    /// A trait a `with` names on an entity local (`if let e: Entity with Freezable =
    /// x`, `on use(by: Entity with Freezable)`): the entity, the trait's name, the
    /// hidden local holding the thing on it that offers the trait, and the trait.
    trait_withs: Vec<(LocalId, String, LocalId, u16)>,
    /// A `let` that is another local under a second name (`let e = other`), and the
    /// local it names: what is known of one holds of the other.
    copies: Vec<(LocalId, LocalId)>,
    /// Where a `.case` on a line of its own was read as a field of the line above
    /// (reported): the branch it was meant to end says nothing more.
    continued: Vec<TextRange>,
    /// The function, when it is a struct's that computes only (not `acts`) [H3]:
    /// an assignment to anything but a local is a change, whatever the name.
    computes: Option<String>,
    /// The next expression checked is handled (`try`, `??`, `match`): if it is a
    /// call that can fail, it may stand there. [`Self::expr`] takes this on entry
    /// and hands it to that call alone, so nothing written inside the call, or
    /// around it, is handled with it.
    handling: bool,
    /// While checking a call's arguments: why its function takes whole numbers
    /// (`Coins are whole numbers.`), for the "has decimals" message.
    whole_numbers: Option<String>,
    /// While checking an amount's count (`payment.split(n)`, `Coins.mint(n, …)`):
    /// where the count is written, the amount's name for players, and whether it
    /// splits, for the "can have decimals" message [a2].
    counting: Option<(TextRange, String, bool)>,
    /// The next expression checked is `start`ed: if it is a call, it runs
    /// alongside, so it may wait wherever it is written [M3]. Taken on entry by
    /// [`Self::expr`], as `handling` is.
    starting: bool,
    /// The next expression checked is a statement of its own. Taken likewise.
    statement: bool,
    /// How deep the checker is in the code it is checking: one for each expression,
    /// block and `else` branch it is inside, which is at most what the parser
    /// counts for the same place (call K). The inside of a `{…}` in text is parsed
    /// counting on from here, so 256 levels holds through text.
    depth: usize,
    /// Inside a `defer`: nothing there may wait [H5].
    in_defer: bool,
    /// The type wanted where a bare name is being checked, handed to
    /// [`Self::name`] through here: an argument more would grow every
    /// expression's frame (call K) [rung 13].
    name_wants: Option<Ty>,
    /// In an `upgrade(old)`: the old record's name [O5].
    old: Option<String>,
    /// The next `old.x` is the value of an `if let` or the left of `??`, where a
    /// missing value is handled.
    old_ok: bool,
    /// A `predicted on` handler: `server { }` may stand in it [P2].
    predicted: bool,
    /// Locals an `if let` bound (their `with` is written after a type there).
    let_bound: Vec<LocalId>,
    /// Inside `server { }`.
    in_server: bool,
    /// A handler whose code waits, checked as the function it runs as [M2].
    handler_fn: bool,
    /// The statement being checked, its line end and `;` included.
    stmt_node: TextRange,
    /// The loops over a list (`for x in world.all(…)`) or a map (`for k, v in
    /// m`) the code being checked is inside: where each starts, and whether it
    /// goes over a map. What it goes over is this run's alone, so nothing waits
    /// inside one.
    /// Each loop over a list or map the checker is inside: the loop's name, whether
    /// it is over a map, and whether its items name entities.
    list_loops: Vec<(TextRange, bool, bool)>,
    /// The loops over lists whose bodies wait: each becomes a `while` over the
    /// list and its place, which a paused call keeps [lang-core-2].
    waiting_loops: Vec<TextRange>,
    /// The body is an `on every` timer's code [T5]: it can't wait.
    timer: bool,
    /// The body is a block's `on broken`: its cell holds what replaced it, so the
    /// block's properties are read as they were and can't be written [B3;
    /// blocks-1].
    broken: bool,
    /// The body is an `on catch_up`'s: it runs once, before anyone sees what came
    /// back, so it can't wait [B5, dec:1342].
    catch_up: bool,
    /// Statements the one being checked needs before it (a range's ends, worked out
    /// once before its loop): the block puts them first.
    pending: Vec<Stmt>,
    /// The list function whose closure is being checked (`max_by`): a closure
    /// computes a value and nothing else [T3].
    closure: Option<&'static str>,
    /// Each `if let name = source` whose block is being checked: the local it
    /// unwraps, and the name it gives it. Using the source inside is t3's mistake.
    unwrapping: Vec<(LocalId, String)>,
    /// The closure being checked tried to wait (reported).
    closure_waits: bool,
    /// How many loops the code being checked is inside, within its own body (a
    /// `defer` starts again from none): where `break` and `continue` may stand [M8].
    loops: u32,
    /// Inside `server { }`: how many loops were around the block.
    server_loops: u32,
    /// The next expression checked is where a map may stand: what it is asked of,
    /// an entry's key, or the map a loop goes over [A5]. Taken by [`Self::expr`].
    map_ok: bool,
    /// The mod the next member names its type by: a found block's block type
    /// (`thing.block?.beltworks.Conveyor`), an entity's component
    /// (`by.belta.Gauge`) [X1, X5]. Taken by [`Self::found_block_member`] and
    /// [`Self::member_of`].
    member_mod: Option<String>,
    /// The parameters that take one of the mod's components (`d: Door`): a `pub var`
    /// of it is changed through them as through `entity.Door` [the owner's
    /// decision, 2026-12-05].
    taken: Vec<LocalId>,
    /// The function is one a brain names as a task [H4]: its name. Every way out
    /// says how it went.
    task: Option<String>,
    /// A brush's `cell` or `mask` [E3]: it works out one position's answer (the
    /// block it becomes, or whether the brush paints it), and changes nothing.
    cell: bool,
    /// That function is the brush's `mask` [E3; brush-mask]: its words say so.
    mask: bool,
    /// `cell`'s position parameter's name: `edit.set` of it is `return` (s2's fix).
    cell_at: Option<String>,
    /// Where a refusal was said that a later error would only repeat: a handle's
    /// `sets:` naming a var is s3, not also a type mismatch [E5].
    quiet: Option<TextRange>,
    /// The handle's drag being checked was refused before its arguments were.
    drag_refused: bool,
    /// Checking a block timer's interval, where a count of ticks (`20t`) is the
    /// engine's to time [B4; blocks-1b].
    ticks_ok: bool,
    /// A `wait`'s operand being checked, where `world.fill(…)` may stand [B6;
    /// world-fill].
    fill_at: Option<TextRange>,
    /// Checking a started call's arguments, which the run works out before the
    /// task starts (`start ring(count_ropes())`).
    start_args: bool,
    /// The quick fix of a brush's world edit (P0946), worked out from the written
    /// call before its arguments are checked: the host function it is for, what
    /// replaces the callee, and the edits to its arguments ([`brush_edit_fix`]).
    brush_fix: Option<(String, &'static str, Vec<crate::diag::Edit>)>,
}

/// A diagnostic, built out of line: the steps of building one are temporaries, and in
/// a debug build every temporary a function writes is in its frame. Built in here,
/// they are gone before the checker goes a level deeper, so a level of nesting costs
/// what the checker keeps across it and no more (call K).
#[inline(never)]
fn diag(build: impl FnOnce() -> Diagnostic) -> Box<Diagnostic> {
    Box::new(build())
}

/// What looking up what a call names gave.
enum Lookup {
    /// The function.
    Found(Box<CallTarget>),
    /// No call after all: the value it is, or an error already reported.
    Done(Box<Expr>),
    /// Nothing of that name (reported): the arguments are still checked.
    Unknown,
}

/// A function of the mod a call names, as the call needs it.
struct CallTarget {
    component: u16,
    func: usize,
    qualified: String,
    fname: String,
    ret: Ty,
    fails: Option<Ty>,
    waits: bool,
    /// Its parameters: name and type.
    params: Vec<(String, Ty)>,
    /// What each parameter's `with` asks its value to carry (`p: Player with
    /// Purse`), in the order of [`Self::params`].
    withs: Vec<Vec<String>>,
    /// What a call that leaves each parameter out gives it.
    defaults: Vec<Option<Const>>,
    /// Its last parameter takes any number of values, given bare [C12].
    rest: bool,
}

/// The arms of a `match` as they are checked: what it is over, what the arms have
/// covered so far, and the arms.
struct Arms {
    /// What the match is over.
    over: Over,
    /// The value matched on, as written, and its type: for messages.
    subject: (String, Ty),
    /// When the value is a plain name, that name: a type arm gives it the arm's
    /// type inside the arm ("matching on a name narrows it").
    narrows: Option<String>,
    /// The enum whose cases the arms name: a failing call's reasons, or the value's.
    en: u16,
    /// Over a call that can fail: its success is an arm too.
    failing: bool,
    cases: Vec<String>,
    covered: Vec<bool>,
    /// An arm takes the success.
    ok_arm: bool,
    has_else: bool,
    /// The value may be none (`match target { none => …  t => … }`): the arms
    /// match what is inside, and `none =>` covers the rest [dec:235].
    optional: bool,
    /// An arm without a `where` takes none.
    none_covered: bool,
    /// Over a value that may be none: an arm without a `where` takes every value
    /// inside (a name, `Entity`), but not none.
    inner_all: bool,
    /// The type the arms' values are checked against: the context's, else the
    /// first arm's.
    value_ty: Option<Ty>,
    arms: Vec<Arm>,
    /// Where a quick fix adds the arms the match lacks [O1].
    end: Option<ArmsEnd>,
}

/// Where a quick fix adds arms to a `match` [O1]: the offset, and the text before
/// and after each arm.
struct ArmsEnd {
    at: u32,
    before: String,
    after: String,
}

impl ArmsEnd {
    /// The fix's text: an arm for each pattern, each doing nothing yet.
    fn text(&self, patterns: &[String]) -> String {
        patterns
            .iter()
            .map(|p| format!("{}{p} => {{}}{}", self.before, self.after))
            .collect()
    }
}

/// Where arms go in `m`: on lines of their own at the arms' indent, before the `}`
/// (after the last arm when the `}` shares its line); after the last arm, with a
/// comma, in a match on one line.
fn arms_end(m: ast::MatchExpr<'_>) -> Option<ArmsEnd> {
    let toks = m.syntax().descendant_tokens();
    // The line `toks[i]` starts, when it starts one: the index of its first token
    // (the indent's, if any) and the indent.
    let line_of = |i: usize| -> Option<(usize, String)> {
        let mut j = i;
        while j > 0 && toks[j - 1].kind == SyntaxKind::Whitespace {
            j -= 1;
        }
        let starts = j > 0
            && matches!(
                toks[j - 1].kind,
                SyntaxKind::Newline | SyntaxKind::LineBreak
            );
        starts.then(|| (j, toks[j..i].iter().map(|t| t.text.as_str()).collect()))
    };
    let index_of = |r: TextRange| toks.iter().position(|t| t.range == r);
    let first_tok = |a: ast::MatchArm<'_>| {
        a.syntax()
            .descendant_tokens()
            .into_iter()
            .find(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline)
            .map(|t| t.range)
    };
    let last_tok = |a: ast::MatchArm<'_>| {
        a.syntax()
            .descendant_tokens()
            .into_iter()
            .rev()
            .find(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline)
            .map(|t| t.range)
    };
    let close = toks
        .iter()
        .rposition(|t| t.text == "}" && t.kind == SyntaxKind::Punct)?;
    let first = m.arms().next();
    let last = m.arms().last();
    let arm_line = first
        .and_then(first_tok)
        .and_then(index_of)
        .and_then(line_of);
    match (arm_line, line_of(close), last.and_then(last_tok)) {
        // Arms on lines of their own and the `}` on its own: before the `}`'s line.
        (Some((_, indent)), Some((j, _)), _) => Some(ArmsEnd {
            at: toks[j].range.start,
            before: indent,
            after: "\n".into(),
        }),
        // The `}` after the last arm, on its line.
        (Some((_, indent)), None, Some(end)) => Some(ArmsEnd {
            at: end.end,
            before: format!("\n{indent}"),
            after: String::new(),
        }),
        // No arms yet: one level in from the `}`.
        (None, Some((j, indent)), None) => Some(ArmsEnd {
            at: toks[j].range.start,
            before: format!("{indent}    "),
            after: "\n".into(),
        }),
        // On one line: after the last arm.
        (None, _, Some(end)) => Some(ArmsEnd {
            at: end.end,
            before: ", ".into(),
            after: String::new(),
        }),
        _ => None,
    }
}

/// A closure a `let` keeps (`let weak = foe => foe.Health.current < 10`): its
/// syntax, the names in scope where it was written, and whether a use has checked
/// it yet (a mistake inside it is said once, at its first use) [T2].
#[derive(Clone)]
struct Kept {
    node: std::rc::Rc<SyntaxNode>,
    scopes: Vec<Vec<(String, LocalId)>>,
    used: bool,
}

/// What an arm's pattern gives beside its `Pat`: the names its nested values get,
/// and the tests its literals and nested cases make, in order [C18].
#[derive(Default)]
struct Taken {
    binds: Vec<Stmt>,
    tests: Vec<Expr>,
}

/// What a `match` is over.
#[derive(Clone, Copy)]
enum Over {
    /// An enum's cases: the value's own, or the reasons a call can fail with.
    Enum,
    /// An enum whose cases carry values, which an arm may name [A3].
    Values(crate::ty::Interned<crate::ty::PayloadTy>),
    /// An entity, by what it is: a player, or anything else [F2].
    Entity,
    /// A bool, whose cases are `false` and `true` [C18].
    Bool,
    /// An int or a string, by literals: no fixed set of cases [C18].
    Plain,
}

/// What a call's callee names (see [`Cx::callee`]).
enum Callee<'a> {
    /// `Coins.mint(…)`: the amount's name and `mint`.
    Mint(ast::Expr<'a>, &'a SyntaxToken),
    /// `Step.keep(…)`: an enum whose cases carry values, and the case.
    Case(ast::Expr<'a>, &'a SyntaxToken),
    /// `ItemStack.mint(…)`: a function of a type of the host's, called on the type.
    TypeFn(ast::Expr<'a>, &'a SyntaxToken),
    /// `realm.report(player, …)`: a realm component's function, on the realm the player
    /// is in [K7; base-lib-4].
    Realm(ast::Expr<'a>, &'a SyntaxToken),
    /// `value.f(…)`.
    Method(ast::Expr<'a>, &'a SyntaxToken),
    /// `value?.f(…)`.
    OptMethod(ast::Expr<'a>, &'a SyntaxToken),
    /// `round(x)`, `floor(x)`, `ceil(x)`.
    ToInt(&'a SyntaxToken),
    /// `Pull(…)`: a struct.
    /// The struct as written, and its type.
    Struct(&'a SyntaxToken, Ty),
    /// `BlockPos(x: 4, y: 64, z: -2)`: a block's place from its numbers [B6; areas].
    Place(&'a SyntaxToken),
    /// `.keep(…)`: a case of the enum the context wants.
    DotCase(&'a SyntaxToken),
    /// A bare name in a struct's or an extended type's function.
    HolderOwn(&'a SyntaxToken),
    /// A function at the top of a file of the mod, by its holder [D4].
    TopFn(usize, &'a SyntaxToken),
    /// A bare name in a component: one of its functions.
    OwnFn(&'a SyntaxToken),
    /// Any other bare name in a component.
    Own(&'a SyntaxToken),
    /// `print(…)` (0), `print.warn(…)` (1), `print.error(…)` (2).
    Print(u8, &'a SyntaxToken),
    /// Not something this compiler calls.
    Other,
}

/// What `receiver.name` is (see [`Cx::member_of`]).
enum MemberOf {
    /// A setting's placed thing carrying a component (`let hill: Zone`): that
    /// component's function or `pub var`, on the thing [K2d; base-lib-4].
    Carried(u16),
    /// `ticket.destroy()` on a unique struct [A6; lang-core-4].
    Destroy,
    /// `kind.names` on a trait value: its struct's names [Q7; versioning-1].
    TraitNames,
    /// A function of a needed component, by its index.
    Component(u16),
    /// `v.dot(w)`, `v.without(along: w)` [K14; base-lib-4].
    VecCall,
    /// A struct's field: its index and type.
    Field(usize, Ty),
    /// A struct's `Script` field called with a player: `condition(player)` [Q1].
    Script(usize),
    /// A function of a struct or of a type an `extend` added to, by its holder.
    HolderFn(usize),
    /// A place's coordinate, length or direction.
    Place,
    /// A function of a component on another entity.
    Remote(u16),
    /// A component of the mod on an entity: `player.CoinPurse`.
    EntityComponent(u16),
    /// The thing on an entity that offers a trait a `with` names (`e.Freezable`):
    /// its hidden local and the trait.
    TraitWith(LocalId, u16),
    /// An item of the mod the local player holds, in client code: `me.Wand`.
    HeldItem(u16),
    /// An amount's op.
    Amount,
    /// An enum value's `.name`.
    EnumName,
    /// A host member.
    Host(Box<crate::prelude::HostMember>),
    /// `world.all(…)`: a query [T1].
    Query,
    /// `data.all(Chapter)`: every entry of a kind of data the mod declares [Q2].
    DataAll,
    /// `data.revision(Chapter)`: the kind's revision [rung 13].
    DataRevision,
    /// `out.add(q)` on a list a run keeps in a `var` local [rung 13].
    ListAdd,
    /// `insert(v, at: i)` and `remove(at: i)` on a list kept in a `var`
    /// [lang-core-2].
    ListEdit(ListEdit),
    /// `team.add(QuestProgress)` on an entity, a player or a placed thing
    /// [rung 13].
    AddComponent,
    /// What a `string` is asked (`s.length`, `s.after(p)`) [rung 13; C02]; `None`
    /// for a name a string doesn't have. Asked of text too, to say text isn't taken
    /// apart.
    Str(Option<StrOp>),
    /// A function a trait promises, on a thing that offers it: the trait and the
    /// function's index in it [X3].
    TraitFn(u16, usize),
    /// A thing's `.entity`.
    ThingEntity,
    /// A thing's `.block`: the block it is, or none [X3, X5].
    ThingBlock,
    /// A found block asked whether it is block type `.0`, by key (`.Conveyor`)
    /// [X5].
    BlockAs(String),
    /// A found block's `.position`, its centre [X5].
    BlockCentre,
    /// A found block's `.cell`, where it is as a `BlockPos` [A6].
    BlockCell,
    /// A member of the entity a thing is on, which a thing has too: `.position`.
    OfThingEntity(Box<crate::prelude::HostMember>),
    /// A list's `.count`.
    Count,
    /// What a map is asked [A5].
    Map,
    /// What a list is asked: `.first`, `.max_by(…)` [T3].
    ListFn(ListFn),
    /// A component of the world itself: `world.Waves` [M1].
    WorldComponent(u16),
    /// `entity.nearby(…)` [T1].
    Nearby,
    /// `world.count(…)` [T1].
    WorldCount,
    /// A property of a block read as a type (`soil.moisture`) [B6; blocks-1].
    BlockOf,
    /// Nothing (reported, or the receiver is already a mistake).
    Unknown,
    /// Nothing (reported), and what it was called with is not to be checked.
    Refused,
}

/// A host function's parameters as a call checks them: names and types, and each
/// one's default.
fn host_params(member: &crate::prelude::HostMember) -> (Vec<(String, Ty)>, Vec<Option<Const>>) {
    (
        member
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty))
            .collect(),
        member.params.iter().map(|p| p.default.clone()).collect(),
    )
}

/// What an argument of a struct literal is (see [`Cx::field_arg`]).
enum FieldArg<'a> {
    /// The value of field `0`, of type `1`.
    Value(usize, Ty, ast::Expr<'a>),
    /// No field's value (reported), with a value to check all the same.
    Alone(ast::Expr<'a>),
    /// Nothing to check.
    Skip,
}

/// A host function about to be called: what [`Cx::host_member`] holds, boxed,
/// across the call's arguments.
struct HostFn {
    member: Box<crate::prelude::HostMember>,
    params: Vec<(String, Ty)>,
    defaults: Vec<Option<Const>>,
}

/// The target of `requests.send` in the prelude [A7, P6; items-screens-1].
pub const REQUEST_SEND: &str = "guest:client.request";
/// `play_cue`'s target: in client code it gives the `Cue` it played [tags-and-cues].
pub const PLAY_CUE: &str = "Client.play_sound";

/// The entity functions that act at a place they are given (`at:`) and on no
/// entity, so a bare call of one reaches the world where there is no entity (a
/// block's code, a glue on a block) [A6; the owner's decision, 2026-12-05].
pub const WORLD_REACHING: &[&str] = &[PLAY_CUE];
/// `tags.add` and `tags.remove`: a tag changed through the press's reaction [P3;
/// tags-and-cues].
pub const TAGS_ADD: &str = "guest:tags.add";
pub const TAGS_REMOVE: &str = "guest:tags.remove";
/// `Loot.roll(table)`'s target: a list of stacks, given the call's place [B7; blocks-1b].
pub const LOOT_ROLL: &str = "guest:loot.roll";
/// `world.fill(area, with:)`'s target: only waited [B6; world-fill].
pub const WORLD_FILL: &str = "guest:world.fill";
/// `world.replace(@a, with: @b, in: area)` and `edit.revert()`: edits waited as a
/// fill is [TIER-2 A6].
pub const WORLD_REPLACE: &str = "guest:world.replace";
pub const EDIT_REVERT: &str = "guest:edit.revert";

/// Whether `target` is an edit of the world a script waits for: a fill, a replace or
/// a revert [B6; world-fill; TIER-2 A6].
pub fn is_world_edit(target: &str) -> bool {
    matches!(target, WORLD_FILL | WORLD_REPLACE | EDIT_REVERT)
}
/// `analytics.emit("name", key: value, …)`'s target: its fields are the call's own
/// labelled arguments [TIER-2 A4].
pub const ANALYTICS_EMIT: &str = "guest:analytics.emit";
/// `world.spawn`: with `with:`, its new thing's first values [TIER-2 D6; reach].
pub const SPAWN: &str = "guest:spawn";
/// The most vars `with:` gives: one bit each in the call's mask [TIER-2 D6].
pub const SPAWN_WITH_VARS: usize = 64;
/// The most characters of an event's name a script writes: the engine's 96, less the
/// mod's id that it puts in front [TIER-2 A4].
pub const ANALYTICS_NAME_CHARS: usize = 64;
/// The most fields an event carries, and characters of a field's key (the engine's).
pub const ANALYTICS_FIELDS: usize = 32;
pub const ANALYTICS_KEY_CHARS: usize = 40;

/// The targets of `open_screen` in the prelude start so [C5; items-screens-1].
pub const SCREEN_OPEN: &str = "guest:screen.open";

/// Whether `member` is a host call the checker takes as a form of its own:
/// `requests.send`, `Loot.roll`, `world.fill` and `open_screen`.
fn is_host_form(member: &crate::prelude::HostMember) -> bool {
    member.target.as_deref().is_some_and(|t| {
        t == REQUEST_SEND
            || t == LOOT_ROLL
            || is_world_edit(t)
            || t == ANALYTICS_EMIT
            || t == SPAWN
            || t.starts_with(SCREEN_OPEN)
    })
}

/// What a screen is about, as the call that opens it passes it after its arguments:
/// the place of its document's subject in this list [C5; items-screens-1].
pub const SCREEN_SUBJECTS: &[&str] = &["me", "world", "realm", "experience", "entity", "team"];

/// An analytics field's tag for a value of type `t` that is one number: `i` for a
/// whole one (an int, a moment, a time of day), `f` for a decimal (a float, or a unit's
/// number in its base unit) [TIER-2 A4].
fn patina_ir_flat(t: Ty) -> Option<char> {
    match t {
        Ty::Int | Ty::Moment | Ty::TimeOfDay => Some('i'),
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => Some('f'),
        _ => None,
    }
}

/// A time of day by its name, in seconds from midnight: `.midnight`, `.dawn`
/// (06:00), `.noon` and `.dusk` (18:00), as the engine's sky has them [TIER-2 A5].
pub fn time_of_day_named(name: &str) -> Option<i64> {
    Some(match name {
        "midnight" => 0,
        "dawn" => 6 * 3600,
        "noon" => 12 * 3600,
        "dusk" => 18 * 3600,
        _ => return None,
    })
}

/// What is said of one call by what it is written in (see [`Cx::expr`]).
#[derive(Clone, Copy, Default)]
struct How {
    /// Its failure is handled (`try`, `??`, `match`), so it may be a call that fails.
    handled: bool,
    /// It is `start`ed: it runs alongside, so it is no wait of this body's [M3].
    started: bool,
    /// It is a statement: nothing takes its value, so the arms of a `match` or a
    /// `wait first` written as one need not agree on one.
    statement: bool,
}

/// The operand of `e` that brings its decimals: past each operator whose other
/// side is an int made a float (or a whole number), as far as that goes; and
/// whether it got past one.
fn brings_decimals(e: &Expr) -> (&Expr, bool) {
    let whole = |x: &Expr| match x.kind {
        ExprKind::ToFloat(_) => true,
        ExprKind::Float(b) => f64::from_bits(b).fract() == 0.0,
        _ => false,
    };
    let mut at = e;
    let mut beside_int = false;
    while let ExprKind::Binary(_, a, b) = &at.kind {
        at = match (whole(a), whole(b)) {
            (true, false) => b,
            (false, true) => a,
            _ => break,
        };
        beside_int = true;
    }
    (at, beside_int)
}

/// "5% of 50 is 2.5" for a fraction `f` between 0 and 1: the first of 10, 20, 50,
/// 100, 200, 500, … whose part `f` is at least 1 and not whole [a2].
fn fraction_example(f: f64) -> Option<String> {
    if !(f > 0.0 && f < 1.0) {
        return None;
    }
    let mut scale = 1.0;
    for _ in 0..12 {
        scale *= 10.0;
        for step in [1.0, 2.0, 5.0] {
            let n = step * scale;
            let part = n * f;
            if part >= 1.0 && (part - part.round()).abs() > 1e-9 {
                return Some(format!(
                    "{}% of {} is {}",
                    short(f * 100.0),
                    short(n),
                    short(part)
                ));
            }
        }
    }
    None
}

/// A number as it is said: no trailing zeros, at most six decimals.
fn short(x: f64) -> String {
    let s = format!("{x:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// An expression's source text, as written.
fn node_text(e: ast::Expr<'_>) -> String {
    e.0.text().trim().to_string()
}

/// Where an assignment to a `pub var` of another component of the mod goes: the
/// entity it is on (none for a needed component, on this one), the component, and
/// the var [C3].
struct Through {
    entity: Option<Box<Expr>>,
    component: u16,
    var: String,
}

fn error_expr(range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::Error,
        ty: Ty::Error,
        range,
    }
}

impl Cx<'_> {
    /// Report `d` (see [`diag`]).
    #[inline(never)]
    fn report(&mut self, d: Box<Diagnostic>) {
        if d.is_error() && self.quiet == Some(d.range) {
            return;
        }
        self.diags.push(*d);
    }

    fn declare(
        &mut self,
        name: &str,
        ty: Ty,
        mutable: bool,
        range: TextRange,
        init: Option<Expr>,
    ) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            mutable,
            range,
        });
        self.inits.push(init);
        self.scopes
            .last_mut()
            .expect("a scope")
            .push((name.to_string(), id));
        id
    }

    /// A local's name is not a member's, so a bare name is never one of two things
    /// [C7]: the same for `let`, `for`, `if let` and the name a `match` gives a
    /// success. In a struct's function it is not one of the struct's fields either,
    /// which are read by their bare names. And it is a value, so it starts with a
    /// small letter [C8].
    fn local_name(&mut self, name: &SyntaxToken) {
        crate::items::lower_name_check(name, &mut self.diags);
        crate::items::mod_name_check(self.cx.prelude, name, &mut self.diags);
        let member =
            self.component
                .member_range(&name.text)
                .or_else(|| match self.component.holder {
                    Holder::Struct(Ty::Struct(s)) | Holder::Extend(Ty::Struct(s))
                        if s.field(&name.text).is_some() =>
                    {
                        Some(self.component.name_range)
                    }
                    _ => None,
                });
        let Some(member) = member else { return };
        self.report(diag(|| {
            Diagnostic::error(
                "P0202",
                name.range,
                format!(
                    "`{}` already belongs to `{}`.",
                    name.text, self.component.name
                ),
            )
            .label(member, "the member")
            .help("A local can't reuse a member's name, so it's always clear which one you mean: rename the local.")
        }));
    }

    fn lookup(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.iter().rev().find(|(n, _)| n == name).map(|(_, id)| *id))
    }

    fn a(&self, ty: Ty) -> String {
        ty.a_named(&self.cx)
    }

    /// A one-line function's body, `=> value`: the value is what the function gives
    /// back, or, for a function that gives nothing, a line that runs [T2, call I].
    fn arrow(&mut self, v: ast::Expr<'_>) -> Vec<Stmt> {
        let range = v.range();
        self.stmt_node = range;
        if self.ret == Ty::Unit {
            let e = self.expr(v, None);
            if e.ty != Ty::Unit && !e.ty.is_error() {
                self.report(diag(|| {
                    Diagnostic::error("P0307", e.range, "this function gives nothing back")
                        .help("say what it gives after its parameters: `-> int`")
                }));
            }
            return vec![Stmt::Expr(e)];
        }
        let ret = self.ret;
        let e = self.expr(v, Some(ret));
        self.expect(&e, ret, "the value given back");
        vec![Stmt::Return {
            value: Some(e),
            range,
        }]
    }

    fn block(&mut self, b: ast::Block<'_>) -> Vec<Stmt> {
        self.scopes.push(Vec::new());
        self.depth += 1;
        let mut out = Vec::new();
        for s in b.stmts() {
            let st = self.stmt(s);
            out.append(&mut self.pending);
            out.extend(st);
        }
        self.depth -= 1;
        self.scopes.pop();
        out
    }

    fn stmt(&mut self, s: AS<'_>) -> Option<Stmt> {
        let range = statement_range(s.syntax());
        self.stmt_node = s.syntax().range;
        match s {
            AS::Let(l) => self.let_stmt(l, range),
            AS::Assign(a) => self.assign_stmt(a, range),
            AS::If(i) => Some(self.if_stmt(i)),
            AS::Emit(e) => self.emit_stmt(e, range),
            AS::Return(r) => self.return_stmt(r, range),
            AS::Expr(e) => self.expr_stmt(e),
            // A `fail` whose reason is a mistake (reported) still leaves the body.
            AS::Fail(f) => {
                let (case, values) = self.fail_case(f.value(), range).unwrap_or((0, Vec::new()));
                Some(Stmt::Fail {
                    case,
                    values,
                    range,
                })
            }
            AS::While(w) => self.while_stmt(w, range),
            AS::For(f) => self.for_stmt(f, range),
            AS::Context(sv) => self.context_stmt(sv, range),
            AS::Defer(d) => self.defer_stmt(d, range),
            AS::Break(b) => self.loop_exit(b.syntax(), "break"),
            AS::Continue(c) => self.loop_exit(c.syntax(), "continue"),
            AS::Error(_) => None,
        }
    }

    /// `break` and `continue` [M8]: out of the loop they are in, or on to its next
    /// turn. Only inside a loop of their own body; a `defer` has no way out [H5].
    fn loop_exit(&mut self, node: &SyntaxNode, word: &str) -> Option<Stmt> {
        let at = TextRange::new(node.range.start, node.range.start + word.len() as u32);
        if self.loops == 0 {
            if self.in_server && self.server_loops > 0 {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0919",
                        at,
                        format!("`{word}` can't reach out of `server {{ }}` to the loop around it"),
                    )
                    .help("the player's machine skips the block, so the loop would go on there: decide in the loop, outside the block")
                }));
            } else if self.in_defer {
                let what = if word == "break" {
                    "leave a loop"
                } else {
                    "go on to a loop's next turn"
                };
                self.no_exit_in_defer(at, word, what);
            } else {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0919",
                        at,
                        format!("`{word}` belongs inside a loop, and this isn't in one"),
                    )
                    .help(if word == "break" {
                        "to leave the function, use `return`"
                    } else {
                        "to leave the function, use `return`; to skip the rest of a block, use `if`"
                    })
                }));
            }
            return None;
        }
        Some(if word == "break" {
            Stmt::Break { range: at }
        } else {
            Stmt::Continue { range: at }
        })
    }

    /// A loop's body, checked as one level of loop deeper.
    fn loop_body(&mut self, body: Option<ast::Block<'_>>) -> Vec<Stmt> {
        self.loops += 1;
        let out = body.map(|b| self.block(b)).unwrap_or_default();
        self.loops -= 1;
        out
    }

    fn let_stmt(&mut self, l: ast::LetStmt<'_>, range: TextRange) -> Option<Stmt> {
        let name = l.name()?;
        if let Some(e) = l.init()
            && let AK::Closure { .. } = e.kind()
        {
            self.keep_closure(l, name, e);
            return None;
        }
        let declared = l.ty().and_then(|t| self.type_ref(t));
        let init = match l.init() {
            Some(e) => self.expr(e, declared),
            None => error_expr(name.range),
        };
        let ty = match declared {
            Some(t) => {
                self.expect(&init, t, &format!("`{}`", name.text));
                t
            }
            None => init.ty,
        };
        if ty == Ty::Unit {
            // A cue, kept outside client code [P6; tags-and-cues].
            let cue = matches!(&init.kind, ExprKind::HostCall { binding, .. }
                if self.cx.prelude.binding(*binding).and_then(|m| m.target.as_deref()) == Some(PLAY_CUE));
            self.report(diag(|| {
                let d = Diagnostic::error("P0303", init.range, "this gives no value to keep");
                if cue {
                    d.help("a cue is kept only in client code: there `play_cue` plays on that machine and gives the `Cue`, which `stop` ends; here it plays for the players near it")
                } else {
                    d
                }
            }));
        }
        // `none` alone doesn't say what is missing.
        let ty = if ty == Ty::None {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0412",
                    init.range,
                    format!(
                        "`{}` starts as `none`, so say what it holds otherwise",
                        name.text
                    ),
                )
                .help(format!("give it a type: `let {}: int? = none`", name.text))
            }));
            Ty::Error
        } else {
            ty
        };
        self.local_name(name);
        let local = self.declare(
            &name.text,
            ty,
            l.keyword() == "var",
            name.range,
            Some(init.clone()),
        );
        if let (ExprKind::Local(of), false) = (&init.kind, l.keyword() == "var") {
            self.copies.push((local, *of));
        }
        Some(Stmt::Let { local, init, range })
    }

    /// `let weak = foe => …`: a closure kept under a name, to be given where a
    /// list function takes one. It is no value at run time: each use compiles it
    /// in place, reading the names it uses when it runs [T2; lang-core-1,
    /// PROVISIONAL]. Kept in a `let` only, with no type written.
    #[inline(never)]
    fn keep_closure(&mut self, l: ast::LetStmt<'_>, name: &SyntaxToken, e: ast::Expr<'_>) {
        if l.keyword() == "var" || l.ty().is_some() {
            let at = name.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0914",
                    at,
                    "a closure is kept in a `let`, with no type written",
                )
                .help("`let weak = foe => foe.Health.current < 10`")
            }));
        }
        self.local_name(name);
        let scopes = self.scopes.clone();
        let local = self.declare(&name.text, Ty::Unit, false, name.range, None);
        self.kept.push((
            local,
            Kept {
                node: std::rc::Rc::new(e.0.clone()),
                scopes,
                used: false,
            },
        ));
    }

    fn assign_stmt(&mut self, a: ast::AssignStmt<'_>, range: TextRange) -> Option<Stmt> {
        let place_expr = a.place()?;
        let op_tok = a.op()?;
        let op = match op_tok.text.as_str() {
            "=" => None,
            "+=" => Some(BinOp::Add),
            "-=" => Some(BinOp::Sub),
            "*=" => Some(BinOp::Mul),
            "/=" => Some(BinOp::FDiv),
            _ => return None,
        };
        // `listings[id] = value` [A5].
        if let AK::Index { base, args } = place_expr.kind() {
            let op = op.is_some().then_some(op_tok);
            return self.map_set(base, &args, op, a.value(), range);
        }
        if let Some(st) = self.host_set(place_expr, op_tok, a.value(), range) {
            return st;
        }
        // A `pub var` of another component of the mod: changed through the function
        // made for it [C3].
        let mut through = None;
        let (place, place_ty, place_name) = match self.pub_var_target(place_expr) {
            Some(Some((t, ty, name))) => {
                through = Some(t);
                (Place::Var(usize::MAX), ty, name)
            }
            Some(None) => return None,
            None => {
                if let Some(st) = self.foreign_assign(place_expr, a.value(), range) {
                    return st;
                }
                self.place(place_expr)?
            }
        };
        if let Ty::Amount(am) = place_ty {
            let coins = self.cx.amounts[am as usize].to_ascii_lowercase();
            self.report(diag(|| Diagnostic::error(
                            "P0707",
                            place_expr.range(),
                            format!("`{place_name}` holds {coins}, which can only be minted or merged, never added to or set."),
                        )
                        .help(format!("merge an amount into it: `{place_name}.merge(…)`"))));
            return None;
        }
        // `*=` and `/=` scale a float or a quantity by a plain number [C6, B8]; any
        // other assignment's value is the place's type.
        let scales = matches!(op, Some(BinOp::Mul | BinOp::FDiv)) && place_ty.is_floating();
        let value = self.expr(a.value()?, (!scales).then_some(place_ty));
        match op {
            None => {
                self.expect(&value, place_ty, &format!("`{place_name}`"));
            }
            // `/` divides exactly, and only a float or a quantity holds the result.
            Some(BinOp::FDiv) if !place_ty.is_floating() => {
                if place_ty == Ty::Int {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0304",
                            op_tok.range,
                            "`/=` divides exactly, which gives a float, and an int can't hold one",
                        )
                        .help("for whole-number division, write `x = x div n`")
                    }));
                } else if !place_ty.is_error() {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0305",
                            op_tok.range,
                            format!(
                                "`/=` works on floats and quantities, but `{place_name}` is {}",
                                self.a(place_ty)
                            ),
                        )
                    }));
                }
                return None;
            }
            Some(_) if scales => {
                let value = self.scale(Box::new(value), &place_name, op_tok);
                return Some(self.assigned(through, place, op, *value, range));
            }
            Some(_) if place_ty.is_floating() => {
                let mut value = value;
                if !value.ty.fits(place_ty) && !self.coerce_zero(&mut value, place_ty) {
                    if let ExprKind::Int(n) = value.kind
                        && place_ty == Ty::Time
                    {
                        // A time is written in `ms`, `s`, `min`, `h` or `d`: a count
                        // of ticks is refused (P0902), since how long one lasts is
                        // the world's.
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0324",
                                value.range,
                                format!("`{place_name}` is a time, but `{n}` has no unit."),
                            )
                            .help(format!(
                                "Write `{n}s`, `{n}min` or `{n}ms`. Only `0` works without a unit."
                            ))
                            .fix(
                                format!("Change to {n}s"),
                                value.range,
                                format!("{n}s"),
                            )
                        }));
                    } else if self.plain_number_given(&value, place_ty) {
                        // A number written without its unit: P0324, with the unit.
                        self.expect(&value, place_ty, &format!("`{place_name}`"));
                    } else if !value.ty.is_error() && !place_ty.is_error() {
                        // One mistake, one code, whatever the var holds [P0306].
                        let (want, what) = (self.a(place_ty), self.a(value.ty));
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0306",
                                value.range,
                                format!(
                                    "`{place_name}` is {want}, so `{}` needs {want}, but this is {what}",
                                    op_tok.text,
                                ),
                            )
                            .label(place_expr.range(), format!("`{place_name}` is {want}"))
                        }));
                    }
                }
                return Some(self.assigned(through, place, op, value, range));
            }
            Some(_) => {
                if !place_ty.is_error() && place_ty != Ty::Int {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0305",
                            op_tok.range,
                            format!(
                                "`{}` works on ints, but `{place_name}` is {}",
                                op_tok.text,
                                self.a(place_ty)
                            ),
                        )
                    }));
                } else if !value.ty.fits(Ty::Int) {
                    let what = self.a(value.ty);
                    self.report(diag(|| Diagnostic::error(
                                    "P0306",
                                    value.range,
                                    format!(
                                        "`{place_name}` is an int, so `{}` needs an int, but this is {what}",
                                        op_tok.text,
                                    ),
                                )
                                .label(place_expr.range(), format!("`{place_name}` is an int"))));
                }
            }
        }
        Some(self.assigned(through, place, op, value, range))
    }

    /// The statement an assignment is: to its place, or, for a `pub var` of another
    /// component of the mod, a call of the function made to change it that way
    /// ([`crate::items::setter_name`]) [C3].
    fn assigned(
        &mut self,
        through: Option<Through>,
        place: Place,
        op: Option<BinOp>,
        value: Expr,
        range: TextRange,
    ) -> Stmt {
        let Some(t) = through else {
            return Stmt::Assign {
                place,
                op,
                value,
                range,
            };
        };
        let comp = &self.cx.components[t.component as usize];
        let Some((func, f)) = comp.func(&crate::items::setter_name(&t.var, op)) else {
            // Made for every change the mod's code writes; one it couldn't make (a
            // var whose type has a mistake) was reported there.
            return Stmt::Expr(error_expr(range));
        };
        let qualified = f.qualified.clone();
        let args = vec![value];
        let kind = match t.entity {
            Some(entity) => ExprKind::RemoteCall {
                entity,
                component: t.component,
                func,
                qualified,
                args,
                fails: None,
                waits: None,
            },
            None => ExprKind::Call {
                component: t.component,
                func,
                qualified,
                args,
                fails: None,
                waits: None,
            },
        };
        Stmt::Expr(Expr {
            kind,
            ty: Ty::Unit,
            range,
        })
    }

    /// `player.Wallet.coins`, `wallet.coins` (a needed component's) or `w.coins` (a
    /// parameter that takes the component) assigned to, where the var is a `pub var`
    /// of the mod's own component: what changes it, its type and how it is written
    /// [C3]. `Some(None)` when the entity's side has a
    /// mistake (reported); `None` for any other place.
    fn pub_var_target(&mut self, place: ast::Expr<'_>) -> Option<Option<(Through, Ty, String)>> {
        let AK::Field {
            base: Some(base),
            name: Some(var),
        } = place.kind()
        else {
            return None;
        };
        // `d.shut = false`, `d` a parameter that takes the component (`d: Door`).
        let taken = match base.kind() {
            AK::Name(t) => self
                .lookup(&t.text)
                .filter(|id| self.taken.contains(id))
                .and_then(|id| match self.locals[id.0 as usize].ty {
                    Ty::Remote(ci) => Some(ci as usize),
                    _ => None,
                }),
            _ => None,
        };
        let (ci, needed) = match base.kind() {
            _ if taken.is_some() => (taken?, false),
            AK::Name(t) if self.lookup(&t.text).is_none() => {
                let (_, need) = self.component.need(&t.text)?;
                (self.component_named(&need.component)?, true)
            }
            AK::Field {
                name: Some(c),
                base: Some(_),
            } => (self.component_named(&c.text)?, false),
            _ => return None,
        };
        let comp = &self.cx.components[ci];
        if comp.foreign.is_some() || self.component.client.is_some() {
            return None;
        }
        let (_, v) = comp.var(&var.text)?;
        if !v.public || matches!(v.ty, Ty::Amount(_)) {
            return None;
        }
        let ty = v.ty;
        let entity = if needed {
            None
        } else {
            let r = self.expr(base, None);
            if r.ty != Ty::Remote(ci as u16) {
                return Some(None);
            }
            Some(Box::new(r))
        };
        let t = Through {
            entity,
            component: ci as u16,
            var: var.text.clone(),
        };
        Some(Some((t, ty, node_text(place))))
    }

    fn emit_stmt(&mut self, e: ast::EmitStmt<'_>, range: TextRange) -> Option<Stmt> {
        let name = e.name()?;
        match self.component.event(&name.text) {
            Some((i, ev)) => {
                let (ev_name, public, params) = (ev.name.clone(), ev.public, ev.params.clone());
                let args = self.args(&ev_name, &params, &e.args(), range);
                Some(Stmt::Emit {
                    event: i,
                    name: ev_name,
                    public,
                    args,
                    range,
                })
            }
            None => {
                let known = self.component.events.iter().map(|e| e.name.as_str());
                let mut d = Diagnostic::error(
                    "P0504",
                    name.range,
                    format!("`{}` has no event `{}`", self.component.name, name.text),
                );
                if let Some(c) = closest(&name.text, known) {
                    d = d.help(format!("did you mean `{c}`?")).fix(
                        format!("change it to `{c}`"),
                        name.range,
                        c.to_string(),
                    );
                } else {
                    d = d.help(format!(
                        "declare it in the component: `event {}`",
                        name.text
                    ));
                }
                self.diags.push(d);
                None
            }
        }
    }

    fn return_stmt(&mut self, r: ast::ReturnStmt<'_>, range: TextRange) -> Option<Stmt> {
        if self.in_defer {
            self.no_exit_in_defer(range, "return", "`return`");
            return None;
        }
        let value = r.value().map(|v| self.expr(v, Some(self.ret)));
        match (&value, self.kind) {
            (Some(e), BodyKind::Handler) => {
                self.report(diag(|| {
                    Diagnostic::error("P0307", e.range, "a handler gives nothing back")
                        .help("write `return` alone")
                }));
            }
            (Some(e), BodyKind::Fn) => {
                if self.ret == Ty::Unit {
                    self.report(diag(|| {
                        Diagnostic::error("P0307", e.range, "this function gives nothing back")
                            .help("write `return` alone, or say what it gives: `-> int`")
                    }));
                } else {
                    let ret = self.ret;
                    self.expect(e, ret, "the value given back");
                }
            }
            (None, BodyKind::Fn) if self.ret != Ty::Unit && !self.ret.is_error() => {
                let want = self.a(self.ret);
                let task = self.task.clone();
                self.report(diag(|| match task.as_deref() {
                    Some(name) => task_way_out(name, range).fix(
                        "Return .failed",
                        TextRange::empty(range.end),
                        " .failed",
                    ),
                    None => Diagnostic::error(
                        "P0319",
                        range,
                        format!("this function must give back {want}"),
                    ),
                }));
            }
            _ => {}
        }
        Some(Stmt::Return { value, range })
    }

    fn expr_stmt(&mut self, e: ast::ExprStmt<'_>) -> Option<Stmt> {
        let written = e.expr()?;
        // `owner?.CoinPurse?.add(bounty)`: through a component the entity may not
        // carry [C2].
        if let AK::Call {
            callee: Some(callee),
            args,
        } = written.kind()
            && let AK::OptField {
                base: Some(through),
                name: Some(f),
            } = callee.kind()
            && let AK::OptField {
                base: Some(source),
                name: Some(component),
            } = through.kind()
            && let Some(ci) = self.component_named(&component.text)
        {
            let range = statement_range(e.syntax());
            return Some(self.opt_component_call(source, component, ci as u16, f, &args, range));
        }
        // `crypt.Waves?.f()`: a world's component, called when the world is open;
        // when it is not, nothing [O8; reach].
        if let AK::Call {
            callee: Some(callee),
            args,
        } = written.kind()
            && let AK::OptField {
                base: Some(through),
                name: Some(f),
            } = callee.kind()
            && let AK::Field {
                base: Some(source),
                name: Some(component),
            } = through.kind()
            && let Some(ci) = self.component_named(&component.text)
        {
            let range = statement_range(e.syntax());
            return Some(self.opt_world_call(source, component, ci as u16, f, &args, range));
        }
        self.statement = true;
        let e = self.expr(written, None);
        self.statement = false;
        if let Some(id) = self.unspent(&e) {
            let name = self.locals[id.0 as usize].name.clone();
            self.report(diag(|| {
                Diagnostic::error("P0706", e.range, format!("`{name}` would vanish here"))
                    .help("an amount can't vanish: merge it, put it somewhere or burn it")
            }));
        }
        // A call that gives nothing, on what this body has just spawned: held until
        // the entity exists, when it is still to come [T1].
        if let Some(held) = self.held_call(&e) {
            return Some(held);
        }
        if !matches!(
            e.kind,
            ExprKind::HostCall { .. }
                | ExprKind::Wait(_)
                | ExprKind::Start { .. }
                | ExprKind::OptChain { .. }
                | ExprKind::Call { .. }
                | ExprKind::RemoteCall { .. }
                | ExprKind::TraitCall { .. }
                | ExprKind::ListAdd { .. }
                | ExprKind::ListEdit { .. }
                | ExprKind::MapPut { .. }
                | ExprKind::MapAt {
                    op: MapOp::Remove,
                    ..
                }
                | ExprKind::AddComponent { .. }
                | ExprKind::Print { .. }
                | ExprKind::Destroy(_)
                | ExprKind::AmountVar { .. }
                | ExprKind::AmountHeld { .. }
                | ExprKind::Try(_)
                | ExprKind::OrExit { .. }
                | ExprKind::OrElse { .. }
                | ExprKind::Match { .. }
                // An entry taken out of a map: the line changes the map [A5].
                | ExprKind::MapKey {
                    op: MapOp::Remove,
                    ..
                }
                | ExprKind::Error
        ) {
            self.report(diag(|| {
                Diagnostic::error("P0308", e.range, "this value is never used")
                    .help("a line on its own must do something, such as call a function")
            }));
        }
        Some(Stmt::Expr(e))
    }

    fn while_stmt(&mut self, w: ast::WhileStmt<'_>, range: TextRange) -> Option<Stmt> {
        let cond = match w.cond() {
            Some(c) => self.expr(c, Some(Ty::Bool)),
            None => error_expr(range),
        };
        self.expect(&cond, Ty::Bool, "the condition");
        let body = self.loop_body(w.body());
        if !cond.ty.is_error() && self.never_ends(&cond, &body) {
            // Designed (examples/scripts/04-tower-defense/mistakes/t4).
            let at = TextRange::new(range.start, range.start + "while".len() as u32);
            let until = w.cond().map(|c| not_text(c).0);
            let empty = w.body().is_some_and(|b| b.stmts().next().is_none());
            self.report(diag(|| {
                let mut d = Diagnostic::error(
                    "P0821",
                    at,
                    "This loop never waits, so it would run forever in one tick.",
                );
                if let Some(until) = &until {
                    d = d.help(format!(
                        "Use `wait until {until}`. It pauses until then, and the rest of the world carries on meanwhile."
                    ));
                    if empty {
                        d = d.fix("Use wait until", range, format!("wait until {until}"));
                    }
                }
                d
            }));
        } else if !cond.ty.is_error() && self.could_wait() && !waits_in(&body) {
            self.never_waits(range);
        }
        Some(Stmt::While {
            cond,
            body,
            step: Vec::new(),
            range,
        })
    }

    /// P0922: `0..xs.count`, a list's places counted with its count in, one past
    /// its last item. Patina's `..` keeps its end in, where Rust's `0..n` leaves it
    /// out; the fix writes `until`, which leaves it out [T4]. Out of line, as the
    /// diagnostics are.
    #[inline(never)]
    fn count_past_end(
        &mut self,
        from: &Expr,
        to: &Expr,
        from_written: ast::Expr<'_>,
        to_written: ast::Expr<'_>,
    ) {
        if !matches!(from.kind, ExprKind::Int(0)) {
            return;
        }
        let ExprKind::Count(list) = &to.kind else {
            return;
        };
        // A list's count, not a count of things in the world.
        if matches!(list.kind, ExprKind::Query { .. }) || list.ty.item().is_none() {
            return;
        }
        let start = from_written.0.text().trim().to_string();
        let end = to_written.0.text().trim().to_string();
        let at = TextRange::new(from_written.range().start, to_written.range().end);
        self.report(diag(|| {
            Diagnostic::warning(
                "P0922",
                at,
                format!("`{start}..{end}` counts `{end}` too, one past the last item"),
            )
            .help(format!(
                "`..` keeps its end in. A list's places go from 0 up to one less than its count: `{start} until {end}`"
            ))
            .fix(
                format!("Write {start} until {end}"),
                at,
                format!("{start} until {end}"),
            )
        }));
    }

    /// Whether a `wait` could stand in the code being checked: a component's own
    /// code on the server, outside a closure, a `defer`, predicted code, `on
    /// catch_up`, a started call's arguments and a function that can fail. Where none
    /// can, a loop that never waits is no mistake to warn about [M8].
    fn could_wait(&self) -> bool {
        self.component.is_attached()
            && self.component.client.is_none()
            && !self.predicted
            && self.closure.is_none()
            && !self.in_defer
            && !self.catch_up
            && !self.start_args
            && self.fails.is_none()
    }

    /// P0890: a `while` none of whose turns waits, beside P0821 (one that can't
    /// end). Its turns all run in the one tick, so one that waits for something to
    /// happen, or runs long, stops at the run's fuel [M8]. Out of line, as the
    /// diagnostics are.
    #[inline(never)]
    fn never_waits(&mut self, range: TextRange) {
        let at = TextRange::new(range.start, range.start + "while".len() as u32);
        self.report(diag(|| {
            Diagnostic::warning(
                "P0890",
                at,
                "this loop never waits, so all its turns run in one tick",
            )
            .help("to wait for something to happen, use `wait until`, or `wait` inside the loop; to count, use `for i in a..b`")
        }));
    }

    /// Whether a `while` can never end inside the run that reaches it: nothing in
    /// its code leaves it or waits, and nothing its condition reads can change.
    ///
    /// It answers yes only when it is sure. The condition may read locals, the
    /// component's own vars and settings, and what the world holds (a run sees the
    /// world as it was when it began: its own spawns and despawns apply after it);
    /// anything else it reads might change, and the answer is no. The code may not
    /// write one of those locals or vars, and when the condition reads a var it may
    /// not call a function of the mod at all, which might write it.
    fn never_ends(&self, cond: &Expr, body: &[Stmt]) -> bool {
        let mut locals: Vec<LocalId> = Vec::new();
        let mut vars: Vec<usize> = Vec::new();
        let mut fixed = true;
        let mut read = |e: &Expr| -> bool {
            match &e.kind {
                ExprKind::Local(id) => locals.push(*id),
                ExprKind::Var(i) => vars.push(*i),
                ExprKind::Int(_)
                | ExprKind::Float(_)
                | ExprKind::Bool(_)
                | ExprKind::Str(_)
                | ExprKind::EnumCase(..)
                | ExprKind::Setting(_)
                | ExprKind::SelfEntity
                | ExprKind::OwnTeam
                | ExprKind::Binary(..)
                | ExprKind::Unary(..)
                | ExprKind::Query { .. }
                | ExprKind::Count(_) => {}
                ExprKind::HostCall { binding, .. } => {
                    let target = self
                        .cx
                        .prelude
                        .binding(*binding)
                        .and_then(|m| m.target.as_deref());
                    if !matches!(target, Some("guest:world" | "guest:world.players")) {
                        fixed = false;
                    }
                }
                _ => fixed = false,
            }
            true
        };
        // The condition, as a statement of its own for the walk.
        let as_stmt = [Stmt::Expr(cond.clone())];
        crate::thir::walk(&as_stmt, &mut |n| match n {
            Node::Expr(e) => read(e),
            Node::Stmt(_) => true,
        });
        if !fixed {
            return false;
        }
        let mut ends = false;
        crate::thir::walk(body, &mut |n| {
            match n {
                // A `break` ends this loop, or one inside it: either way the
                // checker cannot be sure, and says nothing.
                Node::Stmt(Stmt::Return { .. } | Stmt::Fail { .. } | Stmt::Break { .. }) => {
                    ends = true
                }
                Node::Stmt(Stmt::Assign { place, .. }) => match place {
                    Place::Local(id) if locals.contains(id) => ends = true,
                    Place::Var(i) if vars.contains(i) => ends = true,
                    _ => {}
                },
                Node::Stmt(_) => {}
                Node::Expr(e) => match &e.kind {
                    ExprKind::Wait(_) | ExprKind::OrExit { .. } | ExprKind::OptExit { .. } => {
                        ends = true
                    }
                    ExprKind::Call { fails, waits, .. }
                        if fails.is_some() || waits.is_some() || !vars.is_empty() =>
                    {
                        ends = true
                    }
                    ExprKind::RemoteCall { fails, .. } | ExprKind::TraitCall { fails, .. }
                        if fails.is_some() || !vars.is_empty() =>
                    {
                        ends = true
                    }
                    ExprKind::TraitCall { .. } | ExprKind::Start { .. } if !vars.is_empty() => {
                        ends = true
                    }
                    _ => {}
                },
            }
            !ends
        });
        !ends
    }

    fn for_stmt(&mut self, f: ast::ForStmt<'_>, range: TextRange) -> Option<Stmt> {
        let name = f.name()?;
        if let Some(second) = f.value_name() {
            return self.for_map(name, second, f, range);
        }
        let mut items = Vec::new();
        match f.list().map(|l| (l, l.kind())) {
            Some((_, AK::Binary { lhs, op, rhs })) if op.text == ".." => {
                // A range counts whole numbers [T4].
                self.loop_filter(f, Ty::Int);
                return self.for_range(name, lhs, rhs, f, range);
            }
            Some((_, AK::List(xs))) => {
                let mut want = None;
                for x in xs {
                    let e = self.expr(x, want);
                    if want.is_none() && !e.ty.is_error() {
                        want = Some(e.ty);
                    }
                    if let Some(w) = want {
                        self.expect(&e, w, "each item");
                    }
                    items.push(e);
                }
            }
            Some((l, _)) => {
                // A list from somewhere else: a query's, or one a local holds.
                self.map_ok = true;
                let list = self.expr(l, None);
                // A range other than `a..b` written here: `0 until n`, `3 down_to
                // 1`, `0..100 step 10`, or one a local holds [T4].
                if list.ty.range_of().is_some() {
                    self.loop_filter(f, Ty::Int);
                    return self.for_over_range(name, list, f, range);
                }
                let Some(item) = list.ty.item() else {
                    if let Ty::Map(_) = list.ty {
                        // Over a map, a loop names both [A5].
                        let at = name.range;
                        let text = name.text.clone();
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0920",
                                at,
                                "a loop over a map names its key and its value",
                            )
                            .help(format!("`for id, {text} in …`"))
                        }));
                    } else if !list.ty.is_error() {
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0906",
                                l.range(),
                                "`for` loops over a list: one from a query, or one written out (`for n in [3, 2, 1]`)",
                            )
                        }));
                    }
                    // The body is checked all the same, with the name of no type.
                    self.loop_filter(f, Ty::Error);
                    self.scopes.push(Vec::new());
                    self.declare(&name.text, Ty::Error, false, name.range, None);
                    if let Some(b) = f.body() {
                        self.block(b);
                    }
                    self.scopes.pop();
                    return None;
                };
                self.scopes.push(Vec::new());
                let (local, thing) = self.loop_local(f, name, item);
                // What a query for a component found has that component, however
                // the list came here; and what the loop's filter says each item it
                // runs for has [M8].
                let mut carried = self.carried(&list);
                let filter = self.loop_filter(f, item);
                for c in &filter {
                    if !carried.contains(c) {
                        carried.push(c.clone());
                    }
                }
                if !carried.is_empty() {
                    let at = f.filter().map_or(name.range.end, |t| t.range().end);
                    self.withs.push((local, carried, at));
                }
                // An entity or a thing gone while the loop waits drops out of the
                // list it kept, which would move the items after it.
                let drops = matches!(item, Ty::Entity | Ty::Thing(_));
                self.list_loops.push((name.range, false, drops));
                let traits_before = self.trait_withs.len();
                let traits = self.loop_traits(f, name, local, item);
                let body = self.loop_body(f.body());
                self.trait_withs.truncate(traits_before);
                let body = offered(
                    local,
                    item,
                    thing.into_iter().chain(traits),
                    body,
                    name.range,
                );
                let body = filtered(local, item, filter, body, name.range);
                self.list_loops.pop();
                self.scopes.pop();
                if let Some(at) = self.waiting_loops.iter().position(|r| *r == name.range) {
                    self.waiting_loops.remove(at);
                    // A roll's stacks, or a list of unique values a local keeps, are
                    // handed on in their turns, and a wait ends the run: those still
                    // to come would vanish [B7; blocks-1b].
                    if item.is_unique() {
                        let rolled = matches!(&list.kind, ExprKind::HostCall { binding, .. }
                            if self.cx.prelude.binding(*binding).and_then(|m| m.target.as_deref())
                                == Some(LOOT_ROLL));
                        let whose = if rolled { "the roll" } else { "its list" };
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0726",
                                range,
                                format!("this loop waits while {whose} still has stacks to hand on: each one would vanish"),
                            )
                            .help("hand each stack on in its turn and let the loop end: wait after the loop")
                        }));
                    }
                    return Some(self.for_in_waiting(name, local, list, body, range));
                }
                return Some(Stmt::ForIn {
                    local,
                    list,
                    body,
                    range,
                });
            }
            None => {}
        }
        let ty = items.first().map_or(Ty::Error, |e| e.ty);
        if items.is_empty() {
            self.report(diag(|| {
                Diagnostic::error("P0907", range, "`for` needs at least one item to loop over")
            }));
        }
        self.scopes.push(Vec::new());
        let (local, thing) = self.loop_local(f, name, ty);
        let filter = self.loop_filter(f, ty);
        if !filter.is_empty() {
            let at = f.filter().map_or(name.range.end, |t| t.range().end);
            self.withs.push((local, filter.clone(), at));
        }
        let traits_before = self.trait_withs.len();
        let traits = self.loop_traits(f, name, local, ty);
        let body = self.loop_body(f.body());
        self.trait_withs.truncate(traits_before);
        let body = offered(local, ty, thing.into_iter().chain(traits), body, name.range);
        let body = filtered(local, ty, filter, body, name.range);
        self.scopes.pop();
        Some(Stmt::For {
            local,
            items,
            body,
            range,
        })
    }

    /// `for foe: Entity with Effects in entities` [M8]: the type after the loop's
    /// name is its items' type, and the components it names are what an item must
    /// carry for the loop to run for it (the mod's, a dependency's, or a part of the
    /// engine's such as `Brain`; an alias spelled out). Those components; none
    /// without a filter, or when it is wrong (reported, P0906).
    fn loop_filter(&mut self, f: ast::ForStmt<'_>, item: Ty) -> Vec<String> {
        let Some(t) = f.filter() else {
            return Vec::new();
        };
        // `for f: Freezable in entities`: the thing on each that offers it
        // ([`Self::loop_thing`]).
        if self.loop_thing(f, item).is_some() {
            return Vec::new();
        }
        if let Some(declared) = self.type_ref(t)
            && !declared.is_error()
            && !item.is_error()
            && declared != item
        {
            let (h, w) = (self.a(item), self.a(declared));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0906",
                    t.range(),
                    format!("this loop's items are {h}, so its filter can't be {w}"),
                )
                .help("a loop's filter writes its items' type, then what an item must carry to be looped over: `for foe: Entity with Effects in …`")
            }));
            return Vec::new();
        }
        let with = self.cx.prelude.with_of(t);
        if with.is_empty() || item.is_error() {
            return Vec::new();
        }
        if !matches!(item, Ty::Entity | Ty::Player) {
            let h = self.a(item);
            let at = t.range();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0906",
                    at,
                    format!("only an entity carries components, and this loop's items are {h}"),
                )
                .help("take the `with` out")
            }));
            return Vec::new();
        }
        let mut out = Vec::new();
        for (w, at) in with {
            if self.component_named(&w).is_some() || crate::items::host_part(self.cx.prelude, &w) {
                out.push(w);
            } else if self.cx.prelude.with_from_alias(t, &w) {
                // Said at the alias.
            } else if self.with_trait(&w).is_some() {
                // Asked of each item, as an `if let`'s `with` asks it
                // ([`Self::loop_traits`]).
            } else {
                let d = self.no_component(&w, at);
                self.diags.push(d);
            }
        }
        out
    }

    /// The trait an `if let`'s type is when it is one alone (`if let f: Freezable =
    /// e`), with no `with`, no list and no `?`: bound over an entity or a player as
    /// the thing on it that offers the trait [X3; the owner's decision, 2026-12-04].
    fn let_thing(&self, t: ast::TypeRef<'_>) -> Option<u16> {
        if !t.with().is_empty() || t.item().is_some() || t.optional() {
            return None;
        }
        self.with_trait(&t.name()?.text)
    }

    /// `for f: Freezable in entities` [M8, X3; the owner's decision, 2026-12-04]: a
    /// loop's filter that is a trait, over entities or players, runs for the items
    /// that offer it, its name the thing on each that does. The trait; none for any
    /// other filter (a trait over things of that trait is their own type).
    fn loop_thing(&self, f: ast::ForStmt<'_>, item: Ty) -> Option<u16> {
        let t = f.filter()?;
        if !matches!(item, Ty::Entity | Ty::Player) {
            return None;
        }
        self.let_thing(t)
    }

    /// The loop's local, and for a filter that is a trait ([`Self::loop_thing`]) the
    /// local its name is, the thing, and the trait. The item is then in a local no
    /// source names (`f#item`).
    fn loop_local(
        &mut self,
        f: ast::ForStmt<'_>,
        name: &SyntaxToken,
        item: Ty,
    ) -> (LocalId, Option<(LocalId, u16)>) {
        let Some(t) = self.loop_thing(f, item) else {
            self.local_name(name);
            return (
                self.declare(&name.text, item, false, name.range, None),
                None,
            );
        };
        let local = self.declare(
            &format!("{}#item", name.text),
            item,
            false,
            name.range,
            None,
        );
        self.local_name(name);
        let thing = self.declare(&name.text, Ty::Thing(t), false, name.range, None);
        (local, Some((thing, t)))
    }

    /// The traits a loop's filter names in its `with` (`for e: Entity with
    /// Freezable in …`), each the thing on the item that offers it, `e.Freezable`,
    /// in a local of its own: asked of each item as an `if let`'s `with` asks it
    /// [M8, X3; the owner's decision, 2026-12-04]. Over items that aren't entities
    /// the filter's own check says so.
    fn loop_traits(
        &mut self,
        f: ast::ForStmt<'_>,
        name: &SyntaxToken,
        local: LocalId,
        item: Ty,
    ) -> Vec<(LocalId, u16)> {
        let Some(t) = f.filter() else {
            return Vec::new();
        };
        if !matches!(item, Ty::Entity | Ty::Player) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (w, _) in self.cx.prelude.with_of(t) {
            let Some(tr) = self.with_trait(&w) else {
                continue;
            };
            if out.iter().any(|&(_, x)| x == tr) {
                continue;
            }
            let hidden = self.declare(
                &format!("{}.{w}", name.text),
                Ty::Thing(tr),
                false,
                name.range,
                None,
            );
            self.trait_withs.push((local, w, hidden, tr));
            out.push((hidden, tr));
        }
        out
    }

    /// `for x in xs` whose body waits [lang-core-2]: the list worked out once into a
    /// local no source can name (`x#list`), and a `while` over its places (`x#`),
    /// each turn taking the item at its place. A paused call keeps both locals as it
    /// keeps any local, so the loop goes on over the list as it was when it began.
    #[inline(never)]
    fn for_in_waiting(
        &mut self,
        name: &SyntaxToken,
        local: LocalId,
        list: Expr,
        body: Vec<Stmt>,
        range: TextRange,
    ) -> Stmt {
        let at = name.range;
        let list_ty = list.ty;
        let item = list_ty.item().unwrap_or(Ty::Error);
        let held = self.declare(&format!("{}#list", name.text), list_ty, false, at, None);
        let place = self.declare(&format!("{}#", name.text), Ty::Int, true, at, None);
        let read = |id: LocalId, ty: Ty| Expr {
            kind: ExprKind::Local(id),
            ty,
            range: at,
        };
        self.pending.push(Stmt::Let {
            local: held,
            init: list,
            range: at,
        });
        self.pending.push(Stmt::Let {
            local: place,
            init: Expr {
                kind: ExprKind::Int(0),
                ty: Ty::Int,
                range: at,
            },
            range: at,
        });
        let cond = Expr {
            kind: ExprKind::Binary(
                BinOp::Lt,
                Box::new(read(place, Ty::Int)),
                Box::new(count_of(Box::new(read(held, list_ty)), at)),
            ),
            ty: Ty::Bool,
            range: at,
        };
        let mut turn = vec![Stmt::Let {
            local,
            init: Expr {
                kind: ExprKind::ListItem {
                    list: Box::new(read(held, list_ty)),
                    index: Box::new(read(place, Ty::Int)),
                },
                ty: item,
                range: at,
            },
            range: at,
        }];
        turn.extend(body);
        Stmt::While {
            cond,
            body: turn,
            step: vec![Stmt::Assign {
                place: Place::Local(place),
                op: Some(BinOp::Add),
                value: Expr {
                    kind: ExprKind::Int(1),
                    ty: Ty::Int,
                    range: at,
                },
                range: at,
            }],
            range,
        }
    }

    /// `for i in a..b`: every whole number from `a` to `b`, `b` included [T4]. Both
    /// ends are worked out once, before the first pass; an end below the start is
    /// no passes.
    ///
    /// It is a `while` over three locals no source can name: where the count is
    /// (`i#`), where it ends (`i#end`) and whether there is a pass to make
    /// (`i#more`). So a `wait` inside keeps them as it keeps any local, named by the
    /// loop, and nothing overflows at either end of the ints.
    fn for_range(
        &mut self,
        name: &SyntaxToken,
        from: Option<ast::Expr<'_>>,
        to: Option<ast::Expr<'_>>,
        f: ast::ForStmt<'_>,
        range: TextRange,
    ) -> Option<Stmt> {
        let end_of = |me: &mut Self, e: Option<ast::Expr<'_>>, what: &str| {
            let x = match e {
                Some(e) => me.expr(e, Some(Ty::Int)),
                None => error_expr(range),
            };
            me.expect(&x, Ty::Int, what);
            x
        };
        let written = from.zip(to);
        let from = end_of(self, from, "a range's start");
        let to = end_of(self, to, "a range's end");
        if let Some((a, b)) = written {
            self.count_past_end(&from, &to, a, b);
        }
        let at = name.range;
        let int = |kind: ExprKind| Expr {
            kind,
            ty: Ty::Int,
            range: at,
        };
        let cmp = |op: BinOp, a: LocalId, b: LocalId| Expr {
            kind: ExprKind::Binary(
                op,
                Box::new(int(ExprKind::Local(a))),
                Box::new(int(ExprKind::Local(b))),
            ),
            ty: Ty::Bool,
            range: at,
        };
        let count = self.declare(&format!("{}#", name.text), Ty::Int, true, at, None);
        let end = self.declare(&format!("{}#end", name.text), Ty::Int, false, at, None);
        let more = self.declare(&format!("{}#more", name.text), Ty::Bool, true, at, None);
        let flag = || Expr {
            kind: ExprKind::Local(more),
            ty: Ty::Bool,
            range: at,
        };
        self.pending.push(Stmt::Let {
            local: count,
            init: from,
            range: at,
        });
        self.pending.push(Stmt::Let {
            local: end,
            init: to,
            range: at,
        });
        self.pending.push(Stmt::Let {
            local: more,
            init: cmp(BinOp::Le, count, end),
            range: at,
        });
        self.scopes.push(Vec::new());
        self.local_name(name);
        let local = self.declare(&name.text, Ty::Int, false, at, None);
        let mut body = vec![Stmt::Let {
            local,
            init: int(ExprKind::Local(count)),
            range: at,
        }];
        // The statements a nested range needs come out of the block that holds it;
        // none is left over from this loop's own ends.
        let before = std::mem::take(&mut self.pending);
        body.extend(self.loop_body(f.body()));
        self.pending = before;
        self.scopes.pop();
        // The count goes up after each turn, a `continue`'s too [M8].
        let step = vec![
            Stmt::Assign {
                place: Place::Local(more),
                op: None,
                value: cmp(BinOp::Lt, count, end),
                range: at,
            },
            Stmt::If {
                cond: flag(),
                then: vec![Stmt::Assign {
                    place: Place::Local(count),
                    op: Some(BinOp::Add),
                    value: int(ExprKind::Int(1)),
                    range: at,
                }],
                otherwise: Vec::new(),
                range: at,
            },
        ];
        Some(Stmt::While {
            cond: flag(),
            body,
            step,
            range,
        })
    }

    /// `for i in r`, `r` a range of ints that isn't `a..b` written in the loop
    /// [T4]. It is worked out once, before the first pass, into a local no source
    /// can name, and counted as `for i in a..b` is: a `while` over the count and
    /// whether there is a pass to make. A step is taken only when it stays inside
    /// the range, which is asked so that nothing passes either end of the ints:
    /// up, `last >= MIN + step && i <= last - step`; down, `last <= MAX + step &&
    /// i >= last - step`.
    #[inline(never)]
    fn for_over_range(
        &mut self,
        name: &SyntaxToken,
        r: Expr,
        f: ast::ForStmt<'_>,
        range: TextRange,
    ) -> Option<Stmt> {
        let at = name.range;
        if r.ty != Ty::range(Ty::Int) {
            let what = r.ty.name(&self.cx);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0921",
                    r.range,
                    format!("`for` counts whole numbers, and this is a {what}"),
                )
                .help("a range of floats or quantities is asked `in`, or drawn from with `random(in:)`")
            }));
            self.scopes.push(Vec::new());
            self.declare(&name.text, Ty::Error, false, at, None);
            if let Some(b) = f.body() {
                self.block(b);
            }
            self.scopes.pop();
            return None;
        }
        let ty = r.ty;
        let whole = self.declare(&format!("{}#range", name.text), ty, false, at, None);
        let count = self.declare(&format!("{}#", name.text), Ty::Int, true, at, None);
        let more = self.declare(&format!("{}#more", name.text), Ty::Bool, true, at, None);
        let local = |id: LocalId, ty: Ty| Expr {
            kind: ExprKind::Local(id),
            ty,
            range: at,
        };
        let part = |k: usize| Expr {
            kind: ExprKind::Field {
                base: Box::new(local(whole, ty)),
                index: k,
            },
            ty: Ty::Int,
            range: at,
        };
        let int = |n: i64| Expr {
            kind: ExprKind::Int(n),
            ty: Ty::Int,
            range: at,
        };
        let bin = |op: BinOp, a: Expr, b: Expr| Expr {
            ty: match op {
                BinOp::Add | BinOp::Sub => Ty::Int,
                _ => Ty::Bool,
            },
            kind: ExprKind::Binary(op, Box::new(a), Box::new(b)),
            range: at,
        };
        // The step's sign says which way it counts.
        let up = || bin(BinOp::Gt, part(2), int(0));
        let either = |up_value: Expr, down_value: Expr| Expr {
            kind: ExprKind::If {
                cond: Box::new(up()),
                then: Vec::new(),
                then_value: Box::new(up_value),
                otherwise: Vec::new(),
                else_value: Box::new(down_value),
            },
            ty: Ty::Bool,
            range: at,
        };
        self.pending.push(Stmt::Let {
            local: whole,
            init: r,
            range: at,
        });
        self.pending.push(Stmt::Let {
            local: count,
            init: part(0),
            range: at,
        });
        self.pending.push(Stmt::Let {
            local: more,
            init: either(
                bin(BinOp::Le, local(count, Ty::Int), part(1)),
                bin(BinOp::Ge, local(count, Ty::Int), part(1)),
            ),
            range: at,
        });
        self.scopes.push(Vec::new());
        self.local_name(name);
        let i = self.declare(&name.text, Ty::Int, false, at, None);
        let mut body = vec![Stmt::Let {
            local: i,
            init: local(count, Ty::Int),
            range: at,
        }];
        let before = std::mem::take(&mut self.pending);
        body.extend(self.loop_body(f.body()));
        self.pending = before;
        self.scopes.pop();
        let next = either(
            bin(
                BinOp::And,
                bin(BinOp::Ge, part(1), bin(BinOp::Add, int(i64::MIN), part(2))),
                bin(
                    BinOp::Le,
                    local(count, Ty::Int),
                    bin(BinOp::Sub, part(1), part(2)),
                ),
            ),
            bin(
                BinOp::And,
                bin(BinOp::Le, part(1), bin(BinOp::Add, int(i64::MAX), part(2))),
                bin(
                    BinOp::Ge,
                    local(count, Ty::Int),
                    bin(BinOp::Sub, part(1), part(2)),
                ),
            ),
        );
        let step = vec![
            Stmt::Assign {
                place: Place::Local(more),
                op: None,
                value: next,
                range: at,
            },
            Stmt::If {
                cond: local(more, Ty::Bool),
                then: vec![Stmt::Assign {
                    place: Place::Local(count),
                    op: Some(BinOp::Add),
                    value: part(2),
                    range: at,
                }],
                otherwise: Vec::new(),
                range: at,
            },
        ];
        Some(Stmt::While {
            cond: local(more, Ty::Bool),
            body,
            step,
            range,
        })
    }

    /// A block in one of the host's contexts: `server { }` runs only on the
    /// authority, inside a predicted handler [P2]. A word the host doesn't list was
    /// said where every host word is checked ([`crate::surface::check`]).
    fn context_stmt(&mut self, sv: ast::ContextBlock<'_>, range: TextRange) -> Option<Stmt> {
        self.cx.prelude.words().context(sv)?;
        let at = sv.keyword().map_or(range, |k| k.range);
        let word = sv
            .keyword()
            .map_or("server", |k| k.text.as_str())
            .to_string();
        if !self.predicted {
            self.report(diag(|| Diagnostic::error(
                            "P0831",
                            at,
                            format!("`{word} {{ }}` belongs in a predicted handler: everything else already runs only on the server"),
                        )
                        .help("take the block's lines out of it")));
        } else if self.in_server {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0840",
                    at,
                    format!("this is already inside `{word} {{ }}`"),
                )
            }));
        }
        let before = std::mem::replace(&mut self.in_server, true);
        // The player's machine skips the block, so a loop outside it can't be left
        // or turned from inside it: the two machines would disagree [P3].
        let loops = std::mem::replace(&mut self.loops, 0);
        let outer = std::mem::replace(&mut self.server_loops, loops);
        let body = sv.body().map(|b| self.block(b)).unwrap_or_default();
        self.server_loops = outer;
        self.loops = loops;
        self.in_server = before;
        Some(Stmt::Server { body, range })
    }

    fn defer_stmt(&mut self, d: ast::DeferStmt<'_>, range: TextRange) -> Option<Stmt> {
        let before = std::mem::replace(&mut self.in_defer, true);
        // A loop around the `defer` is not the defer's to leave [H5].
        let loops = std::mem::replace(&mut self.loops, 0);
        let body = d.body().map(|b| self.block(b)).unwrap_or_default();
        self.loops = loops;
        self.in_defer = before;
        Some(Stmt::Defer { body, range })
    }

    /// A `defer` cleans up as its block ends, however it ends: it has no way out of
    /// its own [H5, call B]. `range` starts at the word `word` that would be one.
    fn no_exit_in_defer(&mut self, range: TextRange, word: &str, what: &str) {
        let at = TextRange::new(range.start, range.start + word.len() as u32);
        self.report(diag(|| {
            Diagnostic::error(
                "P0816",
                at,
                format!(
                    "a `defer` can't {what}: it runs as its block ends, when the function's result is already decided"
                ),
            )
            .help("a `defer` only cleans up; decide the result before it, in the function's own lines")
        }));
    }

    /// What `place *= value` or `place /= value` scales a float or a quantity by: a
    /// plain number, whole or not. Scaled by a quantity it would be another kind of
    /// thing (`t *= 2s` is not a time).
    fn scale(&mut self, value: Box<Expr>, place: &str, op: &SyntaxToken) -> Box<Expr> {
        match value.ty {
            Ty::Int => to_float(value),
            Ty::Float | Ty::Error => value,
            other => {
                let what = self.a(other);
                let verb = if op.text == "*=" { "scales" } else { "divides" };
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0311",
                        value.range,
                        format!(
                            "`{}` {verb} `{place}` by a plain number, but this is {what}",
                            op.text
                        ),
                    )
                    .label(op.range, "the operator")
                }));
                value
            }
        }
    }

    /// `fail .reason`: the case of the body's error enum it names.
    /// What a `fail` fails with: the case, and the values it carries when the
    /// error's cases carry some (`fail .too_poor(listing.price)`) [A1, A3].
    fn fail_case(
        &mut self,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Option<(u16, Vec<Expr>)> {
        if self.in_defer {
            self.no_exit_in_defer(range, "fail", "fail");
            return None;
        }
        let err = match self.fails {
            Some(t @ (Ty::Enum(_) | Ty::Payload(_))) => t,
            _ => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0704",
                        range,
                        "only a function that says it `fails` can fail",
                    )
                    .help("add `fails` and the reasons to its signature: `-> Coins fails AmountError`")
                }));
                return None;
            }
        };
        let v = value?;
        let x = self.expr(v, Some(err));
        match x.kind {
            ExprKind::EnumCase(_, case) if x.ty == err => Some((case, Vec::new())),
            ExprKind::CaseValue { case, args } if x.ty == err => Some((case, args)),
            ExprKind::Error => None,
            _ => {
                let want = self.a(err);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0705",
                        x.range,
                        format!("`fail` takes a reason: a case of {want}"),
                    )
                }));
                None
            }
        }
    }

    fn if_stmt(&mut self, i: ast::IfStmt<'_>) -> Stmt {
        let range = statement_range(i.0);
        if let Some((name, value)) = i.let_binding() {
            return self.if_let_stmt(i, name, value, range);
        }
        if let Some(m) = i.if_mod() {
            return self.if_mod_stmt(i, m, range);
        }
        let cond = match i.cond() {
            Some(c) => self.expr(c, Some(Ty::Bool)),
            None => error_expr(range),
        };
        self.expect(&cond, Ty::Bool, "the condition");
        let then = i.then_block().map(|b| self.block(b)).unwrap_or_default();
        let otherwise = self.else_stmts(i.else_branch());
        Stmt::If {
            cond,
            then,
            otherwise,
            range,
        }
    }

    /// `if mod beltworks { … } else { … }` [X5; crossmod-1 O]: its block uses the
    /// optional dependency's names, which exist nowhere else
    /// ([`crate::interface::optional_uses`]), and runs when the engine says the mod
    /// loaded (the engine's E2). A required dependency is always there: its block
    /// always runs (P0623).
    fn if_mod_stmt(&mut self, i: ast::IfStmt<'_>, m: &SyntaxToken, range: TextRange) -> Stmt {
        let prelude = self.cx.prelude;
        // Its id, a `-` written `_` (`if mod base_logic`) [the owner's decision,
        // 2026-12-04]; two ids it could be are an error.
        let (dep, clashed) = match prelude.mod_named(m) {
            Ok(id) => (prelude.deps.iter().find(|d| *d == id).cloned(), false),
            Err(d) if d.code == "P0609" => {
                self.report(d);
                (None, true)
            }
            Err(_) => (None, false),
        };
        let cond = match dep {
            None if clashed => ExprKind::Bool(false),
            None => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0622",
                        m.range,
                        format!("`{}` isn't a dependency of this mod", m.text),
                    )
                    .help("`if mod` names an optional dependency: list it under `[deps]` in `mod.toml` with `optional = true`")
                }));
                ExprKind::Bool(false)
            }
            Some(d) if !prelude.optional.contains(&d) => {
                self.report(diag(|| {
                    Diagnostic::warning(
                        "P0623",
                        m.range,
                        format!("`{d}` is a required dependency, so it is always loaded and the block always runs"),
                    )
                    .help(format!("mark it `optional = true` under `[deps]`, or take the block out of `if mod {}`", m.text))
                }));
                ExprKind::Bool(true)
            }
            // An optional one: the engine says whether it loaded [E2].
            Some(d) => ExprKind::ModLoaded(d),
        };
        let then = i.then_block().map(|b| self.block(b)).unwrap_or_default();
        let otherwise = self.else_stmts(i.else_branch());
        Stmt::If {
            cond: Expr {
                kind: cond,
                ty: Ty::Bool,
                range: m.range,
            },
            then,
            otherwise,
            range,
        }
    }

    /// `if let x = value { … } else { … }` [F1]. Only the value and the two blocks are
    /// checked here (call K).
    fn if_let_stmt(
        &mut self,
        i: ast::IfStmt<'_>,
        name: Option<&SyntaxToken>,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Stmt {
        let value = Box::new(match value {
            Some(v) => {
                self.old_ok = self.is_old_field(v);
                // A call that can fail is this statement's to speak of.
                self.handling = true;
                // `if let purse = player.CoinPurse`: the component, when the entity
                // carries one [C2]; a trait's thing likewise [X3].
                let x = match self.asked_shape(v).filter(|_| i.let_type().is_none()) {
                    Some((src, n)) => self.asked_or_member(src, n, v.range()),
                    None => self.expr(v, None),
                };
                self.handling = false;
                self.old_ok = false;
                x
            }
            None => error_expr(range),
        });
        if self.fails_of(&value).is_some() {
            return self.if_let_failing(i, name, value, range);
        }
        let traits_before = self.trait_withs.len();
        let (local, with, bound) = self.if_let_binding(i, name, &value, range);
        if let (ExprKind::Local(source), Some(n)) = (&value.kind, name) {
            self.unwrapping.push((*source, n.text.clone()));
        }
        let then = i.then_block().map(|b| self.block(b)).unwrap_or_default();
        if let (ExprKind::Local(_), Some(_)) = (&value.kind, name) {
            self.unwrapping.pop();
        }
        self.scopes.pop();
        self.trait_withs.truncate(traits_before);
        let otherwise = self.else_stmts(i.else_branch());
        // A trait the `with` names: the block runs only where the entity offers it,
        // else the `else` block does [X3; trait-remainders].
        let then = bound
            .iter()
            .rev()
            .fold(then, |body, &(entity, ty, hidden, t)| {
                vec![with_trait_stmt(
                    entity,
                    ty,
                    hidden,
                    t,
                    body,
                    otherwise.clone(),
                    range,
                )]
            });
        Stmt::IfLet {
            local,
            value: *value,
            with,
            then,
            otherwise,
            range,
        }
    }

    /// `if let x = call() { … } else { … }` over a call that can fail [A1]: the
    /// success is bound and the first block runs; on a failure, the `else` block.
    /// It is the `match` it means, a success arm and `else`, so it is lowered and
    /// followed as one: the call and its arguments are one nested run, undone
    /// together when it fails (A2 as amended by rung 12's open question 2).
    fn if_let_failing(
        &mut self,
        i: ast::IfStmt<'_>,
        name: Option<&SyntaxToken>,
        value: Box<Expr>,
        range: TextRange,
    ) -> Stmt {
        let success = value.ty;
        if let Some(t) = i.let_type() {
            if let Some(declared) = self.type_ref(t)
                && !declared.is_error()
                && !success.is_error()
                && declared != success
            {
                let (w, h) = (self.a(success), self.a(declared));
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0711",
                        t.range(),
                        format!("the success is {w}, so this can't be {h}"),
                    )
                }));
            }
            if let Some((_, at)) = self.cx.prelude.with_of(t).first() {
                let at = *at;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0910",
                        at,
                        "a call's success isn't narrowed by what it has: `with` is for a value that might be `none`",
                    )
                }));
            }
        }
        self.scopes.push(Vec::new());
        let local = match name {
            Some(n) => {
                self.local_name(n);
                self.declare(&n.text, success, false, n.range, None)
            }
            None => self.declare("_", success, false, range, None),
        };
        let then = i.then_block().map(|b| self.block(b)).unwrap_or_default();
        self.scopes.pop();
        let otherwise = self.else_stmts(i.else_branch());
        Stmt::Expr(Expr {
            kind: ExprKind::Match {
                scrutinee: value,
                arms: vec![
                    Arm {
                        pat: Pat::Ok(Some(local)),
                        binds: Vec::new(),
                        guard: None,
                        stmts: then,
                        value: None,
                    },
                    Arm {
                        pat: Pat::Else,
                        binds: Vec::new(),
                        guard: None,
                        stmts: otherwise,
                        value: None,
                    },
                ],
            },
            ty: Ty::Unit,
            range,
        })
    }

    /// The name an `if let` binds, in a scope of its own (left open for the block),
    /// the components its type says the value must have [F2], and each trait its
    /// `with` names ([`TraitBound`]).
    fn if_let_binding(
        &mut self,
        i: ast::IfStmt<'_>,
        name: Option<&SyntaxToken>,
        value: &Expr,
        range: TextRange,
    ) -> (LocalId, Vec<String>, Vec<TraitBound>) {
        // `if let p: Player with CoinPurse = to`: a player or an entity that is
        // always there, narrowed by the components it must have [F2].
        let narrows = i
            .let_type()
            .is_some_and(|t| !self.cx.prelude.with_of(t).is_empty() || self.let_thing(t).is_some());
        let inner = match value.ty {
            Ty::Opt(t) => *t,
            Ty::Error => Ty::Error,
            t @ (Ty::Player | Ty::Entity) if narrows => t,
            other => {
                let what = self.a(other);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0326",
                        value.range,
                        format!(
                            "`if let` takes a value that might be `none`, but this is always {what}"
                        ),
                    )
                    .help("use a plain `let` for a value that is always there")
                }));
                Ty::Error
            }
        };
        // `if let t: Entity with Effects = …`: a type the value must be, and
        // components it must have; the branch runs only when it has them [F2].
        let mut with_names: Vec<String> = Vec::new();
        let mut with = Vec::new();
        let mut traits: Vec<String> = Vec::new();
        let mut with_at = name.map_or(range.start, |n| n.range.end);
        // `if let f: Freezable = e`: the thing on the entity that offers the trait
        // [X3; the owner's decision, 2026-12-04].
        let thing = i
            .let_type()
            .and_then(|t| self.let_thing(t))
            .filter(|_| matches!(inner, Ty::Entity | Ty::Player));
        if let Some(t) = i.let_type().filter(|_| thing.is_none()) {
            with_at = t.range().end;
            if let Some(declared) = self.type_ref(t)
                && !declared.is_error()
                && !inner.is_error()
                && declared != inner
            {
                let (w, h) = (self.a(declared), self.a(inner));
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0331",
                        t.range(),
                        format!("this value is {h} when it's there, so it can't be {w}"),
                    )
                }));
            }
            for (w, at) in self.cx.prelude.with_of(t) {
                match self.component_named(&w) {
                    Some(_) => {
                        with_names.push(self.held(&w));
                        with.push(self.held(&w));
                    }
                    // A part of the engine's an entity may have (`Brain`): tested as
                    // a component is, and reached as one [F12].
                    None if crate::items::host_part(self.cx.prelude, &w) => {
                        with_names.push(w.clone());
                        with.push(w);
                    }
                    // A `pub` trait (the mod's or a dependency's): the thing on the
                    // entity that offers it, asked as `x.Freezable?` is [X3;
                    // trait-remainders].
                    None if self.with_trait(&w).is_some() => {
                        traits.push(w);
                    }
                    // An alias's wrong component is said at the alias.
                    None if self.cx.prelude.with_from_alias(t, &w) => {}
                    None => {
                        let d = self.no_component(&w, at);
                        self.diags.push(d);
                    }
                }
            }
        }
        self.scopes.push(Vec::new());
        let mut bound = Vec::new();
        if let Some(t) = thing {
            // The entity in a local no source names, the thing in the name's.
            let n = name.map_or("_", |n| n.text.as_str());
            let local = self.declare(&format!("{n}#entity"), inner, false, range, None);
            if let Some(n) = name {
                self.local_name(n);
            }
            let at = name.map_or(range, |n| n.range);
            let hidden = self.declare(n, Ty::Thing(t), false, at, None);
            bound.push((local, inner, hidden, t));
            return (local, with, bound);
        }
        let local = match name {
            Some(n) => {
                self.local_name(n);
                self.declare(&n.text, inner, false, n.range, None)
            }
            None => self.declare("_", inner, false, range, None),
        };
        if matches!(inner, Ty::Entity | Ty::Player) {
            for tname in traits {
                let Some(t) = self.with_trait(&tname) else {
                    continue;
                };
                let hidden = self.declare(
                    &format!("{}.{tname}", name.map_or("_", |n| n.text.as_str())),
                    Ty::Thing(t),
                    false,
                    range,
                    None,
                );
                self.trait_withs.push((local, tname, hidden, t));
                bound.push((local, inner, hidden, t));
            }
        }
        if matches!(inner, Ty::Entity | Ty::Player) {
            // What the value is known to carry already (it came from a query for a
            // component) the name carries too.
            for c in self.carried(value) {
                if !with_names.contains(&c) {
                    with_names.push(c);
                }
            }
            self.withs.push((local, with_names, with_at));
            self.let_bound.push(local);
        }
        (local, with, bound)
    }

    /// What follows an `if`'s block: an `else` block, or `else if`.
    fn else_stmts(&mut self, branch: Option<Else<'_>>) -> Vec<Stmt> {
        self.depth += 1;
        let out = match branch {
            Some(Else::Block(b)) => self.block(b),
            Some(Else::If(nested)) => vec![self.if_stmt(nested)],
            None => Vec::new(),
        };
        self.depth -= 1;
        out
    }

    /// A branch used as a value: its statements, then its last expression's value.
    fn value_block(&mut self, b: ast::Block<'_>, expected: Option<Ty>) -> (Vec<Stmt>, Expr) {
        self.scopes.push(Vec::new());
        self.depth += 1;
        let stmts: Vec<AS<'_>> = b.stmts().collect();
        let mut out = Vec::new();
        let mut value = None;
        for (k, s) in stmts.iter().enumerate() {
            if k + 1 == stmts.len()
                && let AS::Expr(e) = s
                && let Some(x) = e.expr()
            {
                value = Some(self.expr(x, expected));
                continue;
            }
            let st = self.stmt(*s);
            out.append(&mut self.pending);
            out.extend(st);
        }
        self.depth -= 1;
        self.scopes.pop();
        let value = value.unwrap_or_else(|| {
            let at = TextRange::empty(b.range().end.saturating_sub(1));
            // Its value was written, and read as part of the line above (reported).
            let within = b.range();
            let read_on = self
                .continued
                .iter()
                .any(|r| within.start <= r.start && r.end <= within.end);
            if !read_on {
                self.report(diag(|| {
                    Diagnostic::error("P0320", at, "this branch gives no value")
                        .help("an `if` used as a value gives each branch's last expression")
                }));
            }
            error_expr(at)
        });
        (out, value)
    }

    fn if_expr(&mut self, i: ast::IfExpr<'_>, expected: Option<Ty>) -> Expr {
        let range = i.range();
        let cond = match i.cond() {
            Some(c) => self.expr(c, Some(Ty::Bool)),
            None => error_expr(range),
        };
        self.expect(&cond, Ty::Bool, "the condition");
        let (then, then_value) = match i.then_block() {
            Some(b) => self.value_block(b, expected),
            None => (Vec::new(), error_expr(range)),
        };
        // The other branch is checked against the first's type: a bare `0` there
        // takes its unit.
        let want = expected.or(Some(then_value.ty).filter(|t| !t.is_error()));
        let (otherwise, mut else_value) = match i.else_branch() {
            Some(ElseExpr::Block(b)) => self.value_block(b, want),
            Some(ElseExpr::If(nested)) => (Vec::new(), self.if_expr(nested, want)),
            None => {
                self.report(diag(|| {
                    Diagnostic::error("P0321", range, "an `if` used as a value needs an `else`")
                        .help("say what it gives when the condition is false")
                }));
                (Vec::new(), error_expr(range))
            }
        };
        let mut then_value = then_value;
        let ty = self.unify(&mut then_value, &mut else_value);
        Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then,
                then_value: Box::new(then_value),
                otherwise,
                else_value: Box::new(else_value),
            },
            ty,
            range,
        }
    }

    /// The one type the arms of a `match` or a `wait first` give, each arm made a
    /// value of it: the type the context wants, else what the arms agree on as the
    /// branches of an `if` do (a `Player` beside an `Entity` is an entity, a value
    /// beside a `T?` or `none` is a `T?`). An arm that is neither is an error at the
    /// arm.
    fn join<'e>(&mut self, values: impl Iterator<Item = &'e mut Expr>, expected: Option<Ty>) -> Ty {
        let mut values: Vec<&mut Expr> = values.collect();
        let ty = expected.unwrap_or_else(|| {
            let mut joined: Option<Ty> = None;
            for v in &values {
                let t = v.ty;
                if t.is_error() {
                    continue;
                }
                joined = Some(match joined {
                    None => t,
                    Some(cur) if t.fits(cur) => cur,
                    Some(cur) if cur.fits(t) => t,
                    Some(Ty::None) => Ty::opt(t),
                    Some(cur) if t == Ty::None => Ty::opt(cur),
                    Some(cur) => cur,
                });
            }
            joined.unwrap_or(Ty::Error)
        });
        for v in &mut values {
            self.expect(v, ty, "each arm's value");
            let range = v.range;
            let x = std::mem::replace(&mut **v, error_expr(range));
            **v = self.coerce(x, ty);
        }
        ty
    }

    /// The type both branches give, a bare `0` taking the other's unit.
    fn unify(&mut self, a: &mut Expr, b: &mut Expr) -> Ty {
        if a.ty.is_error() || b.ty.is_error() {
            return Ty::Error;
        }
        if a.ty == b.ty {
            return a.ty;
        }
        // One side stands for the other's type (a `Player` for an `Entity`, a value
        // for a `T?`): it becomes that type's value.
        if a.ty.fits(b.ty) {
            let x = std::mem::replace(a, error_expr(a.range));
            *a = self.coerce(x, b.ty);
            return b.ty;
        }
        if b.ty.fits(a.ty) {
            let x = std::mem::replace(b, error_expr(b.range));
            *b = self.coerce(x, a.ty);
            return a.ty;
        }
        if self.coerce_zero(b, a.ty) {
            return a.ty;
        }
        if self.coerce_zero(a, b.ty) {
            return b.ty;
        }
        let (x, y) = (self.a(a.ty), self.a(b.ty));
        self.report(diag(|| {
            Diagnostic::error(
                "P0322",
                b.range,
                format!("the branches give different types: {x} and {y}"),
            )
            .label(a.range, "the first branch's")
        }));
        Ty::Error
    }

    /// Make a literal `0` a zero of quantity type `want` [D18].
    fn coerce_zero(&self, e: &mut Expr, want: Ty) -> bool {
        if want.is_floating() && matches!(e.kind, ExprKind::Int(0)) {
            e.kind = ExprKind::Float(0f64.to_bits());
            e.ty = want;
            return true;
        }
        if want == Ty::Float
            && let ExprKind::Int(n) = e.kind
        {
            e.kind = ExprKind::Float((n as f64).to_bits());
            e.ty = Ty::Float;
            return true;
        }
        false
    }

    /// An expression that leaves an amount in flight behind: a split or a mint
    /// whose value is never kept.
    fn unspent(&self, e: &Expr) -> Option<LocalId> {
        let _ = e;
        None
    }

    fn type_ref(&mut self, t: ast::TypeRef<'_>) -> Option<Ty> {
        let mut said = Vec::new();
        let ty = crate::items::written_type_in(
            self.cx.prelude,
            &self.component.file,
            self.cx.amounts,
            t,
            &mut said,
        );
        for d in said {
            self.report(Box::new(d));
        }
        ty
    }

    /// An assignable place: its id, type and name.
    fn place(&mut self, e: ast::Expr<'_>) -> Option<(Place, Ty, String)> {
        match e.kind() {
            AK::Name(t) => {
                if let Some(id) = self.lookup(&t.text) {
                    let local = &self.locals[id.0 as usize];
                    if !local.mutable {
                        let decl = local.range;
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0309",
                                t.range,
                                format!("`{}` can't change: only a `var` can", t.text),
                            )
                            .label(decl, "declared here")
                            .help("declare a local with `var` to change it later")
                        }));
                    }
                    let ty = self.locals[id.0 as usize].ty;
                    return Some((Place::Local(id), ty, t.text.clone()));
                }
                if let Some((i, v)) = self.component.var(&t.text) {
                    return Some((Place::Var(i), self.var_ty(v), t.text.clone()));
                }
                if let Some((_, s)) = self.component.setting(&t.text) {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0323",
                            t.range,
                            format!(
                                "`{}` is a setting: code reads it but can't change it",
                                t.text
                            ),
                        )
                        .label(s.name_range, "the setting")
                        .help("make it a `var` if it changes while the game runs")
                    }));
                    return None;
                }
                // `seen += amount` in a struct's function: state it meant to keep,
                // which it can't [H3, u1].
                if let Some(fname) = self.computes.clone() {
                    let d = crate::purity::struct_change(
                        self.cx.prelude,
                        self.component.holder,
                        &fname,
                        t.range,
                    );
                    self.report(diag(|| d));
                    return None;
                }
                self.unknown_name(t);
                None
            }
            // Client code changes only looks: another component's var is game
            // state (designed: examples/scripts/08-grapple/mistakes/q3) [P6].
            AK::Field {
                base: Some(base),
                name: Some(field),
            } if self.component.client.is_some()
                && matches!(base.kind(), AK::Name(t) if self.component.need(&t.text).is_some()) =>
            {
                self.report(diag(|| Diagnostic::error("P0850", field.range, "Client code can only change how things look.")
                        .help(format!(
                            "`{}` is game state: only the server (or predicted code) changes it. To ask the server for something, send a `request` (A7).",
                            field.text
                        ))));
                None
            }
            // `block.stage = 1`: the block's own state, made as the mod [B2].
            AK::Field {
                base: Some(base),
                name: Some(field),
            } if self.component.is(KindClass::PerHandle)
                && matches!(base.kind(), AK::Name(t) if t.text == "block")
                && self.lookup("block").is_none() =>
            {
                let comp = self.component;
                if comp.property(&field.text).is_none() {
                    let is_member = self
                        .cx
                        .prelude
                        .host_ty("ThisBlock")
                        .is_some_and(|ty| self.cx.prelude.member(ty, &field.text).is_some());
                    if is_member {
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0466",
                                field.range,
                                format!(
                                    "`block.{}` can't change: it is where the block is, not its state",
                                    field.text
                                ),
                            )
                            .help("a block's state is its definition's properties")
                        }));
                    } else {
                        self.block_property(field, e.range());
                    }
                    return None;
                }
                let x = self.block_property(field, e.range())?;
                let ExprKind::BlockProp(i) = x.kind else {
                    return None;
                };
                if self.broken {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0498",
                            field.range,
                            format!(
                                "the block is broken: `block.{}` reads as it was, and its cell holds what replaced it",
                                field.text
                            ),
                        )
                        .help("to put a block back, set it: `world.set_block(block.position, to: …)`")
                    }));
                    return None;
                }
                Some((Place::BlockProp(i), x.ty, format!("block.{}", field.text)))
            }
            // `self.times += 1` in a component: the member by its bare name (P0204,
            // independent audit, 2026-12-05, finding 20).
            AK::Field {
                base: Some(base),
                name: Some(field),
            } if matches!(base.kind(), AK::Name(t) if t.text == "self")
                && self.lookup("self").is_none()
                && self.component.member_range(&field.text).is_some() =>
            {
                let AK::Name(t) = base.kind() else {
                    return None;
                };
                let name = field.text.clone();
                self.report(diag(|| {
                    Diagnostic::error("P0204", t.range, "members are used by their bare name")
                        .help(format!(
                            "write `{name}`, not `self.{name}`: `self` only passes the whole component"
                        ))
                }));
                None
            }
            _ => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0310",
                        e.range(),
                        "only a local or a member can be assigned to",
                    )
                }));
                None
            }
        }
    }

    /// `block.stage`: a property of the block this run is about, typed from its
    /// definition [B2]. `None` for a member of the block that is no property
    /// (`position`, `near`); an error expression for neither.
    fn block_property(&mut self, n: &SyntaxToken, range: TextRange) -> Option<Expr> {
        let comp = self.component;
        let def = comp.block().and_then(|b| b.def.as_ref());
        let Some((i, p)) = comp.property(&n.text) else {
            if self
                .cx
                .prelude
                .host_ty("ThisBlock")
                .is_some_and(|ty| self.cx.prelude.member(ty, &n.text).is_some())
            {
                return None;
            }
            let file = def.map_or("its definition", |d| d.file_name()).to_string();
            let names: Vec<&str> = def
                .map(|d| d.properties.iter().map(|p| p.name.as_str()).collect())
                .unwrap_or_default();
            let close = closest(&n.text, names.iter().copied()).map(str::to_string);
            let listed = if names.is_empty() {
                String::new()
            } else {
                format!(" ({})", names.join(", "))
            };
            self.report(diag(|| {
                let d = Diagnostic::error(
                    "P0464",
                    n.range,
                    format!(
                        "`block` has no `{}`: its properties are those of {file}{listed}",
                        n.text
                    ),
                );
                match close {
                    Some(c) => d.help(format!("did you mean `{c}`?")).fix(
                        format!("change it to `{c}`"),
                        n.range,
                        c,
                    ),
                    None => d.help(format!("add `{}` to the properties in {file}", n.text)),
                }
            }));
            return Some(error_expr(range));
        };
        let ty = match &p.kind {
            crate::blocks::PropKind::Int { .. } => Ty::Int,
            crate::blocks::PropKind::Bool => Ty::Bool,
            crate::blocks::PropKind::Enum(cases) => {
                let cases = cases.join(", ");
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0463",
                        n.range,
                        format!(
                            "a property that names its values (`{}`: {cases}) isn't built in this compiler yet",
                            n.text
                        ),
                    )
                }));
                return Some(error_expr(range));
            }
        };
        Some(Expr {
            kind: ExprKind::BlockProp(i as u16),
            ty,
            range,
        })
    }

    fn unknown_name(&mut self, t: &SyntaxToken) {
        // A type two dependencies share, written bare: which is meant? [X1]
        if self.cx.prelude.clash(&t.text).is_some() {
            self.diags.push(crate::items::no_type(self.cx.prelude, t));
            return;
        }
        let mut names: Vec<String> = self
            .scopes
            .iter()
            .flat_map(|s| s.iter().map(|(n, _)| n.clone()))
            .collect();
        names.extend(self.component.vars.iter().map(|v| v.name.clone()));
        names.extend(self.component.settings.iter().map(|v| v.name.clone()));
        names.extend(self.component.needs.iter().map(|v| v.name.clone()));
        let mut d = Diagnostic::error(
            "P0203",
            t.range,
            format!("there is nothing called `{}` here", t.text),
        );
        if let Some(c) = closest(&t.text, names.iter().map(String::as_str)) {
            d = d.help(format!("did you mean `{c}`?")).fix(
                format!("change it to `{c}`"),
                t.range,
                c.to_string(),
            );
        }
        self.diags.push(d);
    }

    /// A setting's plain-number default where a quantity is wanted: the mistake is in
    /// the setting, so it is reported there [D18].
    fn blame_setting(&self, e: &Expr) -> Option<usize> {
        match &e.kind {
            ExprKind::Setting(i) => Some(*i),
            ExprKind::Local(id) => self
                .inits
                .get(id.0 as usize)?
                .as_ref()
                .and_then(|x| self.blame_setting(x)),
            ExprKind::If {
                then_value,
                else_value,
                ..
            } => self
                .blame_setting(then_value)
                .or_else(|| self.blame_setting(else_value)),
            _ => None,
        }
    }

    /// Whether `e` is a number written without its unit where a quantity `want` is
    /// wanted: a literal, or a setting whose default is one. [`Self::expect`] says so
    /// with P0324 and offers the unit [D18].
    fn plain_number_given(&self, e: &Expr, want: Ty) -> bool {
        want.is_quantity()
            && matches!(e.ty, Ty::Int | Ty::Float)
            && (matches!(e.kind, ExprKind::Int(_) | ExprKind::Float(_))
                || self
                    .blame_setting(e)
                    .is_some_and(|i| self.component.settings[i].plain_number))
    }

    /// A count with decimals given to an amount [a2]: "`sold.price * fee` can have
    /// decimals (5% of 50 is 2.5), but coins split into whole numbers.", said at
    /// the operand that brings the decimals.
    #[inline(never)]
    #[cold]
    fn decimals(&mut self, e: &Expr, written: ast::Expr<'_>, units: &str, splits: bool) {
        let text = node_text(written);
        let (at, beside_int) = brings_decimals(e);
        // A setting that is a fraction, times an int: an example of the decimals.
        let example = match (&at.kind, beside_int) {
            (ExprKind::Setting(i), true) => self.component.settings[*i]
                .init
                .as_f64()
                .and_then(fraction_example),
            _ => None,
        };
        let tail = if splits {
            format!("{units} split into whole numbers")
        } else {
            format!("{units} are whole numbers")
        };
        let message = match example {
            Some(x) => format!("`{text}` can have decimals ({x}), but {tail}."),
            None => format!("`{text}` can have decimals, but {tail}."),
        };
        let (range, whole) = (at.range, written.range());
        self.report(diag(|| {
            Diagnostic::error("P0330", range, message)
                .help("Say how to round it: `round(…)`, `floor(…)` or `ceil(…)`.")
                .fix("Wrap in round()", whole, format!("round({text})"))
        }));
    }

    /// Report when `e` doesn't fit `want`.
    fn expect(&mut self, e: &Expr, want: Ty, what: &str) {
        if e.ty.fits(want) {
            return;
        }
        if let (Ty::Thing(t), Ty::Struct(_)) = (want.inner().unwrap_or(want), e.ty) {
            let name = self.cx.prelude.trait_name(t);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0437",
                    e.range,
                    format!(
                        "A struct can't be held as a `{name}`: no struct offers it, so it holds only a thing found in the world."
                    ),
                )
                .help(format!("A `{name}` here is an entity's component that offers it, as `world.all({name})` finds them."))
            }));
            return;
        }
        if want.is_quantity() && matches!(e.ty, Ty::Int | Ty::Float) {
            if let Some(i) = self.blame_setting(e) {
                let s = &self.component.settings[i];
                if s.plain_number {
                    let unit = unit_of(want);
                    let noun = match want {
                        Ty::Angle => "an angle",
                        Ty::Distance => "a distance",
                        Ty::Speed => "a speed",
                        Ty::Acceleration => "an acceleration",
                        Ty::Spin => "a spin",
                        Ty::Rate => "a rate",
                        _ => "a time",
                    };
                    let fixed = format!("{}{unit}", s.init_text);
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0324",
                            s.init_range,
                            format!(
                                "`{}` is used as {noun}, but `{}` is a plain number.",
                                s.name, s.init_text
                            ),
                        )
                        .label(e.range, format!("used as {noun} here"))
                        .help(format!("Only `0` works without a unit. Write `{fixed}`."))
                        .fix(
                            format!("Change to {fixed}"),
                            s.init_range,
                            fixed.clone(),
                        )
                    }));
                    return;
                }
            }
            if matches!(e.kind, ExprKind::Int(_) | ExprKind::Float(_)) {
                let unit = unit_of(want);
                let text = match e.kind {
                    ExprKind::Int(n) => n.to_string(),
                    ExprKind::Float(b) => f64::from_bits(b).to_string(),
                    _ => String::new(),
                };
                let fixed = format!("{text}{unit}");
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0324",
                        e.range,
                        format!(
                            "{what} must be {}, but `{text}` is a plain number.",
                            self.a(want)
                        ),
                    )
                    .help(format!("Only `0` works without a unit. Write `{fixed}`."))
                    .fix(format!("Change to {fixed}"), e.range, fixed.clone())
                }));
                return;
            }
        }
        let (w, h) = (self.a(want), self.a(e.ty));
        // A float never quietly becomes an int: the checker offers `div`, `round`,
        // `floor` or `ceil` [B8].
        let whole = want == Ty::Int && e.ty == Ty::Float;
        self.report(diag(|| {
            let d = Diagnostic::error(
                "P0301",
                e.range,
                format!("{what} must be {w}, but this is {h}"),
            );
            if !whole {
                return d;
            }
            let edit = |at: u32, insert: &str| crate::diag::Edit {
                range: TextRange::empty(at),
                insert: insert.to_string(),
                file: None,
            };
            d.help(
                "a float never quietly becomes an int: make it a whole number with `round(x)`, `floor(x)` or `ceil(x)`, or divide whole numbers with `div`",
            )
            .fix_edits(
                "Round it to a whole number",
                vec![edit(e.range.start, "round("), edit(e.range.end, ")")],
            )
        }));
    }

    /// `out` as the value `want` wants, where one stands for the other: a bare `0`
    /// takes its unit [D18], `none` takes the optional type, a value where a `T?` is
    /// wanted is there [F1], and a `Player` where an `Entity` is wanted is its body.
    /// Every place a value flows to a known type comes through here, so the typed
    /// tree never holds a value whose shape differs from its type's.
    fn coerce(&self, mut out: Expr, want: Ty) -> Expr {
        if !out.ty.fits(want) {
            self.coerce_zero(&mut out, want);
        }
        if out.ty == Ty::None && matches!(want, Ty::Opt(_)) {
            out.ty = want;
        }
        // A `T?` whose `T` has a value it never takes is carried as a `T`; any other
        // says whether it is there first.
        if let Ty::Opt(inner) = want
            && !inner.has_niche()
            && out.ty != want
            && !out.ty.is_error()
            && out.ty != Ty::None
            && out.ty.inner().is_none()
            && out.ty.fits(*inner)
        {
            let range = out.range;
            return Expr {
                kind: ExprKind::Some(Box::new(body_of(out, *inner))),
                ty: want,
                range,
            };
        }
        // One of the mod's components (`d: Door`, `by.Door`) where a trait it offers
        // is wanted: the thing of it on its entity, as `self` is [the owner's
        // decision, 2026-12-05].
        if let (Ty::Thing(tr), Ty::Remote(ci)) = (want, out.ty)
            && let Some(offer) = self.own_offer(ci, tr)
        {
            let range = out.range;
            return Expr {
                kind: ExprKind::OwnThing {
                    entity: Box::new(Expr {
                        kind: out.kind,
                        ty: Ty::Entity,
                        range,
                    }),
                    offer,
                },
                ty: want,
                range,
            };
        }
        body_of(out, want)
    }

    /// The offer of trait `tr` by the mod's own component `ci`, when it offers it:
    /// its type id, the `fnv1a` of its key, a kept thing's offer.
    fn own_offer(&self, ci: u16, tr: u16) -> Option<u64> {
        let c = self.cx.components.get(ci as usize)?;
        if c.foreign.is_some() || !c.offers.iter().any(|(o, _)| *o == tr) {
            return None;
        }
        let key = self.cx.prelude.component_keys.get(&c.name)?;
        Some(patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET))
    }

    /// Check `e`, as a value of type `expected` when the context wants one (see
    /// [`Self::coerce`]). Each kind of expression is checked in a function of its
    /// own, so a level of nesting costs the frames of the kinds in use and no others
    /// (call K).
    fn expr(&mut self, e: ast::Expr<'_>, expected: Option<Ty>) -> Expr {
        let range = e.range();
        // What was said of this expression (it is handled, it is started) is said of
        // it alone: taken here, so whatever is checked inside starts without it.
        let how = How {
            handled: std::mem::take(&mut self.handling),
            started: std::mem::take(&mut self.starting),
            statement: std::mem::take(&mut self.statement),
        };
        let map_ok = std::mem::take(&mut self.map_ok);
        self.depth += 1;
        // The kinds code nests deepest in are told apart here; the others in a
        // function of their own, so this one's frame stays small (call K).
        let mut out = match e.kind() {
            AK::Literal(t) => self.literal_expr(t, expected, range),
            AK::Text(lit) => self.text_node(lit, expected, range),
            AK::Name(t) => {
                self.name_wants = expected;
                self.name(t, range)
            }
            AK::Paren(inner) => self.paren(inner, expected, range, how),
            AK::Binary { lhs, op, rhs } if op.text != "??" => {
                self.operator(lhs, op, rhs, range, expected)
            }
            AK::Field { base, name } => self.field(base, name, e.0, range),
            AK::Asked { base, name } => self.asked(base, name, range),
            AK::Call { callee, args } => self.call(callee, &args, range, expected, how),
            // Here too, so a nested `match` is not also a level of `other_expr`'s.
            AK::Match(m) => self.match_expr(m, expected, range, how.statement),
            _ => self.other_expr(e, expected, range, how),
        };
        self.depth -= 1;
        self.expr_end(&mut out, map_ok, expected);
        out
    }

    /// What [`Self::expr`] does to a value once it is checked. Out of line, so the
    /// frame of `expr`, a level of all nested code, holds only the value (call K;
    /// on Windows, coercing in place there cost two more values' room a level).
    #[inline(never)]
    fn expr_end(&mut self, out: &mut Expr, map_ok: bool, expected: Option<Ty>) {
        // A map is asked what it holds, or looped over: it is not a value of its
        // own in this compiler [A5].
        if !map_ok && matches!(out.ty, Ty::Map(kv) if kv.1.is_unique()) {
            self.not_a_map_value(out);
        }
        if let Some(want) = expected {
            let checked = std::mem::replace(out, error_expr(out.range));
            *out = self.coerce(checked, want);
        }
    }

    /// [`Self::expr`] for the kinds of expression it does not tell apart itself.
    fn other_expr(
        &mut self,
        e: ast::Expr<'_>,
        expected: Option<Ty>,
        range: TextRange,
        how: How,
    ) -> Expr {
        match e.kind() {
            AK::If(i) => self.if_expr(i, expected),
            AK::Prefix { op, operand } => self.prefix(op, operand, expected, range),
            AK::Try(inner) => self.try_expr(inner, range),
            AK::Binary { lhs, op, rhs } => self.or_else(lhs, op, rhs, range),
            AK::OrExit { lhs, op, exit } => self.or_exit(lhs, op, exit, range),
            AK::DotCase(name) => self.dot_case(name, expected, range),
            AK::Wait(w) => self.wait(w, expected, range, how.statement, how.handled),
            AK::Start(inner) => self.start(inner, range),
            // `var out: [Quest] = []`: a list a run builds starts empty [rung 13].
            AK::List(items) if items.is_empty() && matches!(expected, Some(Ty::List(_))) => Expr {
                kind: ExprKind::EmptyList,
                ty: expected.unwrap_or(Ty::Error),
                range,
            },
            // `[5, 8, 12]` anywhere a value goes [T3; lang-core-2].
            AK::List(items) => {
                let items: Vec<ast::Expr<'_>> = items.into_iter().collect();
                self.list_literal(&items, expected, range)
            }
            AK::OptField { base, name } => self.opt_field(base, name, range),
            AK::Closure { .. } => {
                // A closure is not a value in this compiler: the list functions read
                // theirs where it is written, before it gets here.
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0914",
                        range,
                        "a closure goes where a list function takes one, or in a `let` that keeps it, in this compiler",
                    )
                    .help("`max_by`, `min_by`, `any`, `filter` and `count` take one: `foes.max_by(foe => foe.Health.current)`")
                }));
                error_expr(range)
            }
            AK::Index { base, args } => self.index(e, base, &args),
            // `[:]` where a map is wanted: no entries [A5; lang-core-2].
            AK::Map(entries) if entries.is_empty() && matches!(expected, Some(Ty::Map(_))) => {
                Expr {
                    kind: ExprKind::EmptyMap,
                    ty: expected.unwrap_or(Ty::Error),
                    range,
                }
            }
            AK::Map(entries) if !entries.is_empty() => self.map_written(entries, expected, range),
            AK::Map(_) => {
                self.report(diag(|| Diagnostic::error(
                    "P0920",
                    range,
                    "`[:]` is an empty map: say what it maps where it is kept, `var counts: [string: int] = [:]`",
                )));
                error_expr(range)
            }
            _ => error_expr(range),
        }
    }

    /// `ticket.destroy()`: a unique struct's value spent on purpose [A6; lang-core-4].
    /// One that holds coins or an item stack isn't destroyed: the engine conserves
    /// those, so they are burned, with a reason, or handed on first.
    fn destroy(&mut self, receiver: Box<Expr>, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        if !args.is_empty() {
            self.report(diag(|| {
                Diagnostic::error("P0318", range, "`destroy()` takes nothing")
            }));
            return error_expr(range);
        }
        if let Ty::Struct(s) = receiver.ty
            && let Some((field, _)) = s.fields.iter().find(|(_, t)| t.is_unique())
        {
            let (name, field) = (s.name.clone(), field.clone());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0727",
                    range,
                    format!("a `{name}` holds `{field}`, which the engine keeps count of: it can't be destroyed"),
                )
                .help("burn its coins with a reason, or hand its stack on: what is left of it then ends with nothing to keep")
            }));
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::Destroy(receiver),
            ty: Ty::Unit,
            range,
        }
    }

    /// `[1: a, 2: b]`: a map written out [A5; lang-core-4]. Its type is the one
    /// wanted, else its first entry's key and value, each later entry checked
    /// against them. Its keys are what a map's may be, and its values hold nothing
    /// unique: a map of items or coins is filled in its var, one entry at a time.
    fn map_written(
        &mut self,
        entries: Vec<(ast::Expr<'_>, Option<ast::Expr<'_>>)>,
        expected: Option<Ty>,
        range: TextRange,
    ) -> Expr {
        let (mut key_ty, mut value_ty) = match expected.and_then(|t| t.map_types()) {
            Some((k, v)) => (Some(k), Some(v)),
            None => (None, None),
        };
        let mut out = Vec::new();
        for (k, v) in entries {
            let key = self.expr(k, key_ty);
            match key_ty {
                Some(t) => self.expect(&key, t, "the key"),
                None => key_ty = Some(key.ty),
            }
            let value = match v {
                Some(v) => self.expr(v, value_ty),
                None => error_expr(key.range),
            };
            match value_ty {
                Some(t) => self.expect(&value, t, "the value"),
                None => value_ty = Some(value.ty),
            }
            out.push((key, value));
        }
        let (Some(k), Some(v)) = (key_ty, value_ty) else {
            return error_expr(range);
        };
        if k.is_error() || v.is_error() {
            return error_expr(range);
        }
        if !crate::items::map_key_ok(k) {
            let what = self.a(k);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    range,
                    format!("a map's keys are ints, strings, players, entities, enum cases, teams or item ids, and this is {what}"),
                )
            }));
            return error_expr(range);
        }
        if v.is_unique() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    range,
                    "a map that holds items or coins is filled in its var, one entry at a time: `listings[id] = sold`",
                )
            }));
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::MapOf(out),
            ty: Ty::map(k, v),
            range,
        }
    }

    /// `(e)`: what is in the parentheses, and what is said of them is said of it
    /// (`try (f())`).
    fn paren(
        &mut self,
        inner: Option<ast::Expr<'_>>,
        expected: Option<Ty>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let Some(inner) = inner else {
            return error_expr(range);
        };
        self.handling = how.handled;
        self.starting = how.started;
        self.expr(inner, expected)
    }

    /// A team's component named where a `TeamKind` is wanted: its kind's key, as if
    /// written `@game:party`, when the mod's data declares it [M6; rung 13].
    /// Out of line: [`Self::name`] is on every expression's path.
    #[inline(never)]
    fn team_kind_named(
        &mut self,
        t: &SyntaxToken,
        expected: Option<Ty>,
        range: TextRange,
    ) -> Option<Expr> {
        let ty = crate::items::team_kind(self.cx.prelude, expected?)?;
        let key = self.cx.prelude.component_keys.get(&t.text)?.clone();
        if !self.cx.assets.has(&key, "team_kind") {
            let d = crate::items::no_team_kind(t, &key);
            self.report(diag(|| d));
            return Some(error_expr(range));
        }
        Some(Expr {
            kind: ExprKind::Asset(key),
            ty,
            range,
        })
    }

    fn asset_lit(&mut self, t: &SyntaxToken, expected: Option<Ty>, range: TextRange) -> Expr {
        let icx = ItemCx {
            prelude: self.cx.prelude,
            assets: self.cx.assets,
            src: "",
            amounts: self.cx.amounts,
            file: &self.component.file,
            dialect: self.cx.dialect,
        };
        match asset(t, expected, &icx, &mut self.diags) {
            Some((Const::Asset(key), ty)) => Expr {
                kind: ExprKind::Asset(key),
                ty,
                range,
            },
            _ => error_expr(range),
        }
    }

    /// A literal. Text is checked from here a level deeper (its `{…}`), so this only
    /// tells the kinds apart (call K).
    fn literal_expr(&mut self, t: &SyntaxToken, expected: Option<Ty>, range: TextRange) -> Expr {
        match t.kind {
            SyntaxKind::Asset => self.asset_lit(t, expected, range),
            SyntaxKind::Str => self.text_lit(t, expected, range),
            _ => self.plain_lit(t, range),
        }
    }

    /// A number, a quantity, `true` or `false`.
    fn plain_lit(&mut self, t: &SyntaxToken, range: TextRange) -> Expr {
        // A count of ticks in a block timer's interval: a time the engine counts,
        // which nothing in the code reads [blocks-1b].
        if self.ticks_ok
            && t.kind == SyntaxKind::Quantity
            && t.text.strip_suffix('t').is_some_and(|n| {
                !n.is_empty()
                    && n.chars()
                        .all(|c| c.is_ascii_digit() || c == '_' || c == '.')
            })
        {
            return Expr {
                kind: ExprKind::Float(0f64.to_bits()),
                ty: Ty::Time,
                range,
            };
        }
        match literal(t, &mut self.diags) {
            // An int, or a time of day (`20:00`) [A8].
            Some((Const::Int(n), ty)) => Expr {
                kind: ExprKind::Int(n),
                ty,
                range,
            },
            Some((Const::Float(b), ty)) => Expr {
                kind: ExprKind::Float(b),
                ty,
                range,
            },
            Some((Const::Bool(b), _)) => Expr {
                kind: ExprKind::Bool(b),
                ty: Ty::Bool,
                range,
            },
            _ => error_expr(range),
        }
    }

    fn prefix(
        &mut self,
        op: &SyntaxToken,
        operand: Option<ast::Expr<'_>>,
        expected: Option<Ty>,
        range: TextRange,
    ) -> Expr {
        let Some(operand) = operand else {
            return error_expr(range);
        };
        match op.text.as_str() {
            "-" => {
                // The smallest int: its digits alone are one too big for an int, so
                // it is read with its sign.
                if let AK::Literal(t) = operand.kind()
                    && t.kind == SyntaxKind::Int
                {
                    let digits: String = t.text.chars().filter(|c| *c != '_').collect();
                    if digits.parse::<i64>().is_err()
                        && let Ok(n) = format!("-{digits}").parse::<i64>()
                    {
                        return Expr {
                            kind: ExprKind::Int(n),
                            ty: Ty::Int,
                            range,
                        };
                    }
                }
                // A bare `0` takes the unit wanted; nothing else is wanted of what
                // is negated (`-(7 / 2)` is -3.5).
                let x = self.expr(
                    operand,
                    expected.filter(|t| t.is_floating() || self.is_vec(*t)),
                );
                let ty = if x.ty.is_floating() || self.is_vec(x.ty) {
                    x.ty
                } else {
                    Ty::Int
                };
                self.expect(&x, ty, "`-`'s value");
                Expr {
                    kind: ExprKind::Unary(UnOp::Neg, Box::new(x)),
                    ty,
                    range,
                }
            }
            _ => {
                let x = self.expr(operand, Some(Ty::Bool));
                self.expect(&x, Ty::Bool, "`!`'s value");
                Expr {
                    kind: ExprKind::Unary(UnOp::Not, Box::new(x)),
                    ty: Ty::Bool,
                    range,
                }
            }
        }
    }

    /// `entity.Freezable?`: the thing on the entity that offers the trait, or none,
    /// as the engine answers (`entity.offering-on`) [C2, X3; crossmod-1 T, the
    /// engine's E6]. A trait any mod may offer; on an entity value. `player.CoinPurse?`:
    /// the component on the entity, or none when it carries none [C2].
    fn asked(
        &mut self,
        base: Option<ast::Expr<'_>>,
        name: Option<&SyntaxToken>,
        range: TextRange,
    ) -> Expr {
        let (Some(base), Some(name)) = (base, name) else {
            return error_expr(range);
        };
        // `by.belta.Gauge?`: that mod's component on the entity, or none [X1].
        if let AK::Field {
            base: Some(inner),
            name: Some(m),
        } = base.kind()
            && let Some(id) = self.mod_member(inner, m)
        {
            let on = self.receiver(inner);
            if on.ty.is_error() {
                return error_expr(range);
            }
            if self.by_its_mod(on.ty, m, &id, name) {
                let Some(ci) = self.mod_component(&id, &name.text) else {
                    let written = id.replace('-', "_");
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0438",
                            name.range,
                            format!("`{written}` has no component `{}`.", name.text),
                        )
                        .help("a mod's component is named by its mod when it is a `pub component` of that mod")
                    }));
                    return error_expr(range);
                };
                return Expr {
                    kind: ExprKind::ComponentOn(
                        Box::new(body_of(*on, Ty::Entity)),
                        self.cx.components[ci].name.clone(),
                    ),
                    ty: Ty::opt(Ty::Remote(ci as u16)),
                    range,
                };
            }
            let mut mid = self.chained(inner, on, m, None, base.0.range, How::default());
            self.expr_end(&mut mid, true, None);
            if mid.ty.is_error() {
                return error_expr(range);
            }
            return self.asked_on(mid, name, range);
        }
        let on = self.expr(base, None);
        if on.ty.is_error() {
            return error_expr(range);
        }
        self.asked_on(on, name, range)
    }

    /// `on.Name?` of a value already checked: the thing on it that offers trait
    /// `Name`, or its component `Name` (the mod's or a dependency's), or none.
    #[inline(never)]
    fn asked_on(&mut self, on: Expr, name: &SyntaxToken, range: TextRange) -> Expr {
        let prelude = self.cx.prelude;
        if matches!(on.ty, Ty::Entity | Ty::Player)
            && let Some(ci) = self.component_named(&name.text)
        {
            return Expr {
                kind: ExprKind::ComponentOn(
                    Box::new(body_of(on, Ty::Entity)),
                    self.cx.components[ci].name.clone(),
                ),
                ty: Ty::opt(Ty::Remote(ci as u16)),
                range,
            };
        }
        let t = prelude.trait_named(&name.text);
        let what = match (on.ty, t) {
            (Ty::Entity | Ty::Player, Some(t))
                if prelude.is_foreign(&name.text) || prelude.publics.contains(&name.text) =>
            {
                return Expr {
                    kind: ExprKind::ThingOn(Box::new(on), t),
                    ty: Ty::opt(Ty::Thing(t)),
                    range,
                };
            }
            (Ty::Entity | Ty::Player, Some(_)) => format!(
                "`{}` is a trait only this mod can name: ask for one with `world.all({})`",
                name.text, name.text
            ),
            (Ty::Entity | Ty::Player, None) => format!(
                "`{}?` asks an entity for a component or the thing of a trait on it, and `{}` is neither",
                name.text, name.text
            ),
            (ty, _) => format!(
                "`{}?` asks an entity, and this is {}",
                name.text,
                self.a(ty)
            ),
        };
        self.report(diag(|| {
            Diagnostic::error("P0229", name.range, what).help(
                "`x.Name?` is the component `Name` on entity `x`, or the thing on it that offers a `pub` trait, or none",
            )
        }));
        error_expr(range)
    }

    fn field(
        &mut self,
        base: Option<ast::Expr<'_>>,
        name: Option<&SyntaxToken>,
        node: &SyntaxNode,
        range: TextRange,
    ) -> Expr {
        let (Some(b), Some(n)) = (base, name) else {
            return error_expr(range);
        };
        if self.member_through_self(b, n) {
            return error_expr(range);
        }
        // `old.time_left` in an upgrade [O5].
        if let AK::Name(t) = b.kind()
            && self.old.as_deref() == Some(t.text.as_str())
            && self.lookup(&t.text).is_none()
        {
            return self.old_field(n, range);
        }
        // `Axis.yaw`: an enum case; `beltworks.Speed.fast` of a dependency's enum
        // by its mod [X1].
        if let Some(Ty::Enum(id)) = self.type_expr(b) {
            return self.enum_case(id, n, range);
        }
        // `engine.Axis.yaw`: a case of the engine's enum the mod's own type of the
        // name hides [the owner's decision, 2026-12-04].
        if let Some(Ty::Enum(id)) = self.engine_type(b) {
            return self.enum_case(id, n, range);
        }
        // `MotionEnd.arrived` of an enum whose cases carry values.
        if let Some(ty @ Ty::Payload(_)) = self.type_expr(b) {
            return self.case_value(ty, n, None, range);
        }
        // `block.stage`: a property of the block this run is about [B2].
        if let AK::Name(t) = b.kind()
            && t.text == "block"
            && self.component.is(KindClass::PerHandle)
            && self.lookup("block").is_none()
            && let Some(e) = self.block_property(n, range)
        {
            return e;
        }
        // `thing.block?.beltworks.Conveyor`: a found block asked whether it is a
        // dependency's block type, named by its mod, as `beltworks.Speed` names a
        // type [X1, X5].
        if let AK::Field {
            base: Some(inner),
            name: Some(m),
        } = b.kind()
            && let Some(id) = self.mod_member(inner, m)
        {
            return self.mod_member_field(inner, m, id, b, n, node, range);
        }
        if let AK::OptField {
            base: Some(inner),
            name: Some(m),
        } = b.kind()
            && let Some(id) = self.mod_member(inner, m)
        {
            return self.mod_member_opt_field(inner, m, id, b, n, range);
        }
        let before = self.diags.len();
        let receiver = self.receiver(b);
        // `pumps.Element.frost` where `pumps` is nothing: a type of a mod this one
        // doesn't depend on (P0608, independent audit, 2026-12-05, finding 20).
        if let AK::Field {
            base: Some(bb),
            name: Some(tn),
        } = b.kind()
            && tn.text.starts_with(|c: char| c.is_ascii_uppercase())
            && let AK::Name(q) = bb.kind()
            && self.cx.prelude.mods_written(&q.text).is_empty()
        {
            for d in &mut self.diags[before..] {
                if d.code == "P0203" && d.range == q.range {
                    *d = crate::items::no_dependency(self.cx.prelude, q);
                }
            }
        }
        let said = self.diags.len();
        let out = self.chained(b, receiver, n, None, range, How::default());
        if out.ty.is_error() && self.diags.len() == said + 1 {
            self.continued_case(node, n, said);
        }
        out
    }

    /// The mod `m` names in `inner.m`, where that may be a dependency's name before
    /// one of its types (`thing.block?.beltworks.Conveyor`): `m` names exactly one
    /// mod, no local, and `inner.m` is none of what [`Self::field`] tells apart
    /// before it reads its receiver [X1, X5].
    fn mod_member(&self, inner: ast::Expr<'_>, m: &SyntaxToken) -> Option<String> {
        if self.lookup(&m.text).is_some() {
            return None;
        }
        if let AK::Name(t) = inner.kind()
            && self.lookup(&t.text).is_none()
            && (self.old.as_deref() == Some(t.text.as_str())
                || (t.text == "block" && self.component.is(KindClass::PerHandle)))
        {
            return None;
        }
        if self.type_expr(inner).is_some() || self.engine_type(inner).is_some() {
            return None;
        }
        match self.cx.prelude.mods_written(&m.text)[..] {
            [one] => Some(one.to_string()),
            _ => None,
        }
    }

    /// Whether `on.m.n`, on a value of type `on`, names mod `id`'s component `n`
    /// (`by.belta.Gauge`): `on` is an entity or a player, and `m` is no member the
    /// host gives it, or `id` has the component [X1; the owner's decision,
    /// 2026-12-05].
    fn by_its_mod(&self, on: Ty, m: &SyntaxToken, id: &str, n: &SyntaxToken) -> bool {
        matches!(on, Ty::Entity | Ty::Player)
            && (self.cx.prelude.member(on, &m.text).is_none()
                || self.mod_component(id, &n.text).is_some())
    }

    /// Mod `id`'s component `name`, by its index: a dependency's `pub` one, or the
    /// mod's own when `id` is its own [X1].
    fn mod_component(&self, id: &str, name: &str) -> Option<usize> {
        let prelude = self.cx.prelude;
        let held = prelude.component_name("", Some(id), name);
        self.cx.components.iter().position(|c| {
            c.is_attached()
                && c.name == held
                && match &c.foreign {
                    Some(f) => f == id,
                    None => id == prelude.module,
                }
        })
    }

    /// `inner?.m.n`, `m` naming mod `id` ([`Self::mod_member`]): on a block that
    /// may be there (`thing.block?.rollers.Conveyor`), whether it is that mod's
    /// block type `n`, `none` when there is no block; on anything else,
    /// `inner?.m` as [`Self::opt_member`] reads it, then its `n`. `inner` is
    /// checked once.
    #[inline(never)]
    fn mod_member_opt_field(
        &mut self,
        inner: ast::Expr<'_>,
        m: &SyntaxToken,
        id: String,
        b: ast::Expr<'_>,
        n: &SyntaxToken,
        range: TextRange,
    ) -> Expr {
        let value = self.asked_base(inner);
        // `foes.first?.belta.Gauge`: the component of that mod on the entity, when
        // there is one [X1].
        let entity = matches!(value.ty, Ty::Opt(t) if self.by_its_mod(*t, m, &id, n));
        if entity || matches!(value.ty, Ty::Opt(t) if *t == Ty::FoundBlock) {
            self.member_mod = Some(id);
            let out = self.opt_member_on(value, n, None, range, How::default());
            self.member_mod = None;
            return out;
        }
        let mut mid = self.opt_member_on(value, m, None, b.0.range, How::default());
        self.expr_end(&mut mid, true, None);
        self.chained(b, Box::new(mid), n, None, range, How::default())
    }

    /// `inner.m.n`, `m` naming mod `id` ([`Self::mod_member`]): on a found block,
    /// whether it is that mod's block type `n`; on an entity, that mod's component
    /// `n` on it ([`Self::by_its_mod`]); on anything else, `inner.m` read as
    /// [`Self::field`] reads it, then its `n`. `inner` is checked once.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn mod_member_field(
        &mut self,
        inner: ast::Expr<'_>,
        m: &SyntaxToken,
        id: String,
        b: ast::Expr<'_>,
        n: &SyntaxToken,
        node: &SyntaxNode,
        range: TextRange,
    ) -> Expr {
        let receiver = self.receiver(inner);
        // As [`Self::chained`] goes on after a `?.`.
        let found_block = receiver.ty == Ty::FoundBlock
            || (!matches!(inner.kind(), AK::Paren(_))
                && matches!(receiver.ty, Ty::Opt(_))
                && matches!(&receiver.kind, ExprKind::OptChain { then, .. }
                    if then.ty == Ty::FoundBlock));
        // `by.belta.Gauge`: the component of that mod on the entity [X1].
        let entity = self.by_its_mod(receiver.ty, m, &id, n)
            || (!matches!(inner.kind(), AK::Paren(_))
                && matches!(&receiver.kind, ExprKind::OptChain { then, .. }
                    if self.by_its_mod(then.ty, m, &id, n)));
        if found_block || entity {
            self.member_mod = Some(id);
            let out = self.chained(inner, receiver, n, None, range, How::default());
            self.member_mod = None;
            return out;
        }
        let said = self.diags.len();
        let mut mid = self.chained(inner, receiver, m, None, b.0.range, How::default());
        if mid.ty.is_error() && self.diags.len() == said + 1 {
            self.continued_case(b.0, m, said);
        }
        self.expr_end(&mut mid, true, None);
        let said = self.diags.len();
        let out = self.chained(b, Box::new(mid), n, None, range, How::default());
        if out.ty.is_error() && self.diags.len() == said + 1 {
            self.continued_case(node, n, said);
        }
        out
    }

    /// `receiver.n` (called with `call`), `b` the receiver as written. After a
    /// `?.` the chain goes on: in `foes.first?.Health.current` the `.current` is
    /// read only when there is a first foe, and the whole is `none` when there is
    /// not [F11]. A chain in parentheses ends there, and a member the chain gives
    /// that may be `none` itself is read as any optional is (`a?.b?.c`).
    #[inline(never)]
    fn chained(
        &mut self,
        b: ast::Expr<'_>,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let open = !matches!(b.kind(), AK::Paren(_))
            && matches!(receiver.ty, Ty::Opt(_))
            && matches!(&receiver.kind, ExprKind::OptChain { then, .. }
                if !matches!(then.ty, Ty::Opt(_) | Ty::Unit | Ty::Error));
        if !open {
            return self.member(receiver, n, call, range, how);
        }
        let ExprKind::OptChain { value, local, then } = receiver.kind else {
            unreachable!("told apart above")
        };
        let then = self.member(then, n, call, range, how);
        chain_of(*value, local, then, range)
    }

    /// `clicks = 0`, and `.playing` on the next line: a line that starts with `.`
    /// goes on from the line above (the owner kept that rule, SY6), so a case
    /// written on a line of its own reads as a field of the value above it. When
    /// that field read fails (its error is the one at `said`) and an enum has the
    /// case, the error says what happened and offers the line that does start
    /// anew: the enum's name before the `.`.
    fn continued_case(&mut self, node: &SyntaxNode, n: &SyntaxToken, said: usize) {
        let tokens = node.descendant_tokens();
        let Some(at) = tokens.iter().position(|t| t.range == n.range) else {
            return;
        };
        let Some(dot) = tokens[..at].iter().rposition(|t| !t.kind.is_trivia()) else {
            return;
        };
        let starts_its_line = tokens[dot].text == "."
            && tokens[..dot]
                .iter()
                .rev()
                .take_while(|t| t.kind.is_trivia())
                .any(|t| matches!(t.kind, SyntaxKind::LineBreak | SyntaxKind::Newline));
        if !starts_its_line {
            return;
        }
        let owners: Vec<&str> = self
            .cx
            .prelude
            .enums
            .iter()
            .filter(|en| en.cases.contains(&n.text))
            .map(|en| en.name.as_str())
            .collect();
        let Some(owner) = owners.first() else {
            return;
        };
        let whole = TextRange::new(tokens[dot].range.start, n.range.end);
        let mut d = Diagnostic::error(
            "P0205",
            whole,
            format!(
                "`.{}` starts its line, so it goes on from the line above and is read as a field of that line's value",
                n.text
            ),
        )
        .help(format!(
            "a line that starts with `.` continues the one before it; to start a new one, write `{owner}.{}`",
            n.text
        ));
        if owners.len() == 1 {
            d = d.fix(
                format!("Write {owner}.{}", n.text),
                TextRange::empty(whole.start),
                owner.to_string(),
            );
        }
        self.diags.truncate(said);
        self.diags.push(d);
        self.continued.push(whole);
    }

    fn try_expr(&mut self, inner: Option<ast::Expr<'_>>, range: TextRange) -> Expr {
        let Some(inner) = inner else {
            return error_expr(range);
        };
        let x = self.handled(inner);
        // `try` passes a failure up, and a `defer` can't fail [H5].
        if self.in_defer {
            self.no_exit_in_defer(range, "try", "fail");
            return x;
        }
        let Some(err) = self.fails_of(&x) else {
            if !x.ty.is_error() {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0708",
                        x.range,
                        "`try` passes a failure up, but this can't fail",
                    )
                }));
            }
            return x;
        };
        if self.fails != Some(err) {
            let what = self.a(err);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0709",
                    range,
                    format!(
                        "`try` passes the failure up, so this function must say it `fails {}`",
                        err.name(&self.cx)
                    ),
                )
                .help(format!(
                    "add `fails {}` to its signature, or handle {what} here with `??` or `match`",
                    err.name(&self.cx)
                ))
            }));
        }
        let ty = x.ty;
        Expr {
            kind: ExprKind::Try(Box::new(x)),
            ty,
            range,
        }
    }

    fn or_else(
        &mut self,
        lhs: Option<ast::Expr<'_>>,
        op: &SyntaxToken,
        rhs: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Expr {
        let (Some(lhs), Some(rhs)) = (lhs, rhs) else {
            return error_expr(range);
        };
        // `old.time_left ?? 0s` in an upgrade [O5].
        if self.is_old_field(lhs) {
            self.old_ok = true;
            let x = self.expr(lhs, None);
            self.old_ok = false;
            if !matches!(x.kind, ExprKind::OldField(_)) {
                return x;
            }
            let want = x.ty.inner().unwrap_or(Ty::Error);
            let d = self.expr(rhs, Some(want));
            self.expect(&d, want, "the value after `??`");
            return Expr {
                kind: ExprKind::OptOr {
                    value: Box::new(x),
                    default: Box::new(d),
                },
                ty: want,
                range,
            };
        }
        let x = self.handled(lhs);
        // `value ?? default` over a value that might be `none` [F1, F11].
        if let Some(want) = x.ty.inner()
            && self.fails_of(&x).is_none()
        {
            let d = self.expr(rhs, Some(want));
            self.expect(&d, want, "the value after `??`");
            return Expr {
                kind: ExprKind::OptOr {
                    value: Box::new(x),
                    default: Box::new(d),
                },
                ty: want,
                range,
            };
        }
        if self.fails_of(&x).is_none() {
            if !x.ty.is_error() {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0710",
                        op.range,
                        "`??` gives a value when the left side fails, but it can't fail",
                    )
                }));
            }
            return x;
        }
        let want = x.ty;
        let d = self.expr(rhs, Some(want));
        self.expect(&d, want, "the value after `??`");
        Expr {
            kind: ExprKind::OrElse {
                value: Box::new(x),
                default: Box::new(d),
            },
            ty: want,
            range,
        }
    }

    fn or_exit(
        &mut self,
        lhs: Option<ast::Expr<'_>>,
        op: &SyntaxToken,
        exit: ast::ArmBody<'_>,
        range: TextRange,
    ) -> Expr {
        let Some(lhs) = lhs else {
            return error_expr(range);
        };
        let x = self.handled(lhs);
        let optional = x.ty.inner().filter(|_| self.fails_of(&x).is_none());
        if optional.is_none() && self.fails_of(&x).is_none() && !x.ty.is_error() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0710",
                    op.range,
                    "`??` takes the way out when the left side fails, but it can't fail",
                )
            }));
        }
        let exit = match exit {
            ast::ArmBody::Return(r) => self.stmt(AS::Return(r)),
            ast::ArmBody::Fail(f) => self.stmt(AS::Fail(f)),
            ast::ArmBody::Continue(c) => self.stmt(AS::Continue(c)),
            ast::ArmBody::Break(b) => self.stmt(AS::Break(b)),
            _ => None,
        };
        let Some(exit) = exit else {
            return error_expr(range);
        };
        // `value ?? return` over a value that might be `none` [F1, F11].
        if let Some(inner) = optional {
            return Expr {
                kind: ExprKind::OptExit {
                    value: Box::new(x),
                    exit: Box::new(exit),
                },
                ty: inner,
                range,
            };
        }
        let ty = x.ty;
        Expr {
            kind: ExprKind::OrExit {
                value: Box::new(x),
                exit: Box::new(exit),
            },
            ty,
            range,
        }
    }

    fn dot_case(
        &mut self,
        name: Option<&SyntaxToken>,
        expected: Option<Ty>,
        range: TextRange,
    ) -> Expr {
        let Some(n) = name else {
            return error_expr(range);
        };
        match expected.map(|t| t.inner().unwrap_or(t)) {
            Some(Ty::Enum(id)) => self.enum_case(id, n, range),
            Some(ty @ Ty::Payload(_)) => self.case_value(ty, n, None, range),
            // `.noon`: a time of day by its name, where one is wanted [TIER-2 A5].
            Some(Ty::TimeOfDay) if time_of_day_named(&n.text).is_some() => Expr {
                kind: ExprKind::Int(time_of_day_named(&n.text).unwrap_or_default()),
                ty: Ty::TimeOfDay,
                range,
            },
            // `.up`: a direction, one metre long, where a place is wanted or nothing
            // says which enum (`pivot + 1.2m * .up`) [E5; grammar, open].
            want if DIRECTIONS.contains(&n.text.as_str())
                && want.is_none_or(|t| self.is_vec(t)) =>
            {
                self.direction(n, range)
            }
            _ => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0209",
                        n.range,
                        format!("`.{}` doesn't say which enum it comes from", n.text),
                    )
                    .help("write the enum's name before it, or use it where the type is known")
                }));
                error_expr(range)
            }
        }
    }

    fn start(&mut self, inner: Option<ast::Expr<'_>>, range: TextRange) -> Expr {
        let Some(inner) = inner else {
            return error_expr(range);
        };
        self.starting = true;
        let outer = std::mem::replace(&mut self.start_args, true);
        let x = self.expr(inner, None);
        self.start_args = outer;
        self.starting = false;
        match x.kind {
            ExprKind::Call {
                component,
                func,
                qualified,
                args,
                fails,
                ..
            } => {
                if fails.is_some() {
                    self.report(diag(|| Diagnostic::error(
                                "P0812",
                                x.range,
                                "a function that can fail can't be started: its failure would have nowhere to go",
                            )));
                }
                let f = &self.cx.components[component as usize].fns[func];
                if !f.waits {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0813",
                            x.range,
                            format!(
                                "`{}` doesn't wait, so starting it is the same as calling it",
                                f.name
                            ),
                        )
                        .help("call it, or `start` a function that waits")
                    }));
                }

                let params = f.params.iter().map(|p| p.ty).collect();
                Expr {
                    kind: ExprKind::Start {
                        component,
                        func,
                        qualified,
                        args,
                        params,
                    },
                    ty: Ty::Task,
                    range,
                }
            }
            // A dependency's function that waits: started as a function of this
            // component that makes the call and waits with it, so the task is this
            // mod's to keep and cancel [X4, M3; lists-seams S4].
            ExprKind::RemoteCall {
                entity,
                component,
                func,
                qualified,
                args,
                fails,
                waits: _,
            } if self.cx.components[component as usize].foreign.is_some()
                && self.cx.components[component as usize].fns[func].waits =>
            {
                let f = &self.cx.components[component as usize].fns[func];
                let params: Vec<Ty> = std::iter::once(Ty::Entity)
                    .chain(f.params.iter().map(|p| p.ty))
                    .collect();
                let wrapper = crate::remote_starts::wrapper_name(&self.component.name, &qualified);
                let call = Expr {
                    kind: ExprKind::RemoteCall {
                        entity,
                        component,
                        func,
                        qualified,
                        args,
                        fails,
                        // The wrapper waits on it; here it is only the wrapper's
                        // argument, named again by `remote_starts::make` (P0811).
                        waits: None,
                    },
                    ty: x.ty,
                    range: x.range,
                };
                Expr {
                    kind: ExprKind::Start {
                        component: self.comp_index,
                        func: crate::remote_starts::PENDING,
                        qualified: wrapper,
                        args: vec![call],
                        params,
                    },
                    ty: Ty::Task,
                    range,
                }
            }
            ExprKind::Error => error_expr(range),
            _ => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0814",
                        x.range,
                        "`start` runs a function of the mod alongside: `start run_rounds()`",
                    )
                }));
                error_expr(range)
            }
        }
    }

    /// `[a, b, c]` written out: each item worked out in order, of the type the
    /// first (or the place it goes) gives [T3; lang-core-2]. An empty list needs
    /// its type from where it goes.
    #[inline(never)]
    fn list_literal(
        &mut self,
        items: &[ast::Expr<'_>],
        expected: Option<Ty>,
        range: TextRange,
    ) -> Expr {
        if items.is_empty() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0906",
                    range,
                    "an empty list says what it holds where it is kept",
                )
                .help("write the type: `var queue: [Player] = []`")
            }));
            return error_expr(range);
        }
        let mut want = expected.and_then(Ty::item);
        let mut out = Vec::with_capacity(items.len());
        for x in items {
            let e = self.expr(*x, want);
            if want.is_none() && !e.ty.is_error() && e.ty != Ty::None {
                want = Some(e.ty);
            }
            if let Some(w) = want {
                self.expect(&e, w, "each item");
            }
            out.push(e);
        }
        let item = want.unwrap_or(Ty::Error);
        if item.is_unique() {
            let what = self.a(item);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0906",
                    range,
                    format!("a list holds values that can be copied, and this is {what}"),
                )
                .help("keep each in a map's entry or a var of its own")
            }));
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::ListOf(out),
            ty: Ty::list(item),
            range,
        }
    }

    /// The one index in a string's brackets: an int, bare, as a list's
    /// [the owner's decision, 2026-12-05].
    fn str_index(&mut self, args: &[ast::Arg<'_>], range: TextRange) -> Option<Expr> {
        let [one] = args else {
            self.report(diag(|| {
                Diagnostic::error("P0918", range, "a string takes one index: `name[2]`")
            }));
            self.args_alone(Some(args));
            return None;
        };
        if let Some(l) = one.label() {
            let at = l.range;
            self.report(diag(|| {
                Diagnostic::error("P0918", at, "a string's index stands alone: `name[2]`")
            }));
        }
        let v = one.value()?;
        let index = self.expr(v, Some(Ty::Int));
        self.expect(&index, Ty::Int, "a string's index");
        Some(index)
    }

    /// The one index in a list's brackets: an int, bare [lang-core-2].
    fn list_index(&mut self, args: &[ast::Arg<'_>], range: TextRange) -> Option<Expr> {
        let [one] = args else {
            self.report(diag(|| {
                Diagnostic::error("P0918", range, "a list takes one index: `queue[2]`")
            }));
            self.args_alone(Some(args));
            return None;
        };
        if let Some(l) = one.label() {
            let at = l.range;
            self.report(diag(|| {
                Diagnostic::error("P0918", at, "a list's index stands alone: `queue[2]`")
            }));
        }
        let v = one.value()?;
        let index = self.expr(v, Some(Ty::Int));
        self.expect(&index, Ty::Int, "a list's index");
        Some(index)
    }

    /// The place a list that changes is kept: a `var` local or a component var
    /// [lang-core-2]. Said when it is neither.
    fn list_place(&mut self, list: &Expr, what: &str) -> Option<Place> {
        match list.kind {
            ExprKind::Local(id) => {
                let local = &self.locals[id.0 as usize];
                if local.mutable {
                    return Some(Place::Local(id));
                }
                let (decl, name) = (local.range, local.name.clone());
                let at = list.range;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0309",
                        at,
                        format!("`{name}` can't change: only a `var` can"),
                    )
                    .label(decl, "declared here")
                    .help("declare a local with `var` to change it later")
                }));
                None
            }
            ExprKind::Var(i) => Some(Place::Var(i)),
            _ if list.ty.is_error() => None,
            _ => {
                let at = list.range;
                let what = what.to_string();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0206",
                        at,
                        format!("{what} changes a list kept in a `var`"),
                    )
                    .help("keep it in a `var` first: `var parts = …`")
                }));
                None
            }
        }
    }

    /// `x?.players`: a member read through a value that might be `none`, giving
    /// `none` when it is [F11].
    fn opt_field(
        &mut self,
        base: Option<ast::Expr<'_>>,
        name: Option<&SyntaxToken>,
        range: TextRange,
    ) -> Expr {
        let (Some(base), Some(name)) = (base, name) else {
            return error_expr(range);
        };
        self.opt_member(base, name, None, range, How::default())
    }

    /// What a call fails with, when it can: a function's error, or `AmountError`
    /// for a split of a var. A split of a value the run holds can't be busy, and
    /// asking it for more than it holds ends the run at the line (Q1).
    fn fails_of(&self, e: &Expr) -> Option<Ty> {
        match &e.kind {
            ExprKind::Call { fails, .. }
            | ExprKind::RemoteCall { fails, .. }
            | ExprKind::TraitCall { fails, .. } => *fails,
            ExprKind::HostCall { binding, .. } => {
                self.cx.prelude.binding(*binding).and_then(|m| m.fails)
            }
            ExprKind::AmountVar {
                op: AmountOp::Split,
                ..
            } => self.cx.prelude.host_ty("AmountError"),
            ExprKind::Wait(w) if matches!(w.kind, WaitKind::Fill(_)) => {
                self.cx.prelude.host_ty("FillError")
            }
            _ => None,
        }
    }

    /// Check `e`, where a call that can fail is handled.
    fn handled(&mut self, e: ast::Expr<'_>) -> Expr {
        self.handling = true;
        let x = self.expr(e, None);
        self.handling = false;
        x
    }

    /// A call that can fail, standing where nothing handles it.
    fn unhandled(&mut self, e: &Expr, fname: &str) {
        if let Some(err) = self.fails_of(e) {
            let what = err.name(&self.cx);
            self.report(diag(|| Diagnostic::error(
                    "P0703",
                    e.range,
                    format!("`{fname}` can fail with {what}, and the failure must be handled"),
                )
                .help("`match` its cases, give a value or a way out with `??`, or pass it up with `try`")));
        }
    }

    /// `match x { … }`: over a call that can fail, whose success is an arm too [A1],
    /// or over an enum [O1]. Every case, or `else`.
    ///
    /// Only the scrutinee and each arm's body are checked from here, since that is
    /// where the checker goes a level deeper: what an arm matches, and what the
    /// match gives, are functions of their own (call K).
    fn match_expr(
        &mut self,
        m: ast::MatchExpr<'_>,
        expected: Option<Ty>,
        range: TextRange,
        statement: bool,
    ) -> Expr {
        // A level of every nested `match`: across its arms it holds two boxes, and
        // the rest is out of line (call K; 9d41f3e's `Arm`s and values held here
        // took nested matches past the 1 MiB stack on Windows).
        let Some((x, mut arms)) = self.match_head(m, expected) else {
            return error_expr(range);
        };
        for arm in m.arms() {
            self.match_arm(arm, x.ty, &mut arms, statement);
        }
        self.match_end(x, arms, expected, range, statement)
    }

    /// What a `match` is over: its value, checked, and the arms' record.
    #[inline(never)]
    fn match_head(
        &mut self,
        m: ast::MatchExpr<'_>,
        expected: Option<Ty>,
    ) -> Option<(Box<Expr>, Box<Arms>)> {
        let s = m.scrutinee()?;
        let x = self.handled(s);
        let mut arms = self.match_over(&x, expected)?;
        arms.subject.0 = node_text(s);
        arms.end = arms_end(m);
        Some((Box::new(x), arms))
    }

    /// One arm of a `match`: what it matches and its `where` (out of line), then its
    /// body, which is where the checker goes a level deeper.
    fn match_arm(&mut self, arm: ast::MatchArm<'_>, subject: Ty, arms: &mut Arms, statement: bool) {
        self.scopes.push(Vec::new());
        if self.arm_head(arm, subject, arms, statement) {
            let Arms {
                value_ty,
                arms: checked,
                ..
            } = arms;
            let a = checked.last_mut().expect("arm_head pushed the arm");
            a.value = self.arm_body(arm.body(), value_ty, &mut a.stmts, !statement);
        }
        self.scopes.pop();
    }

    /// An arm's pattern and `where`: the arm, its body still to check, goes on the
    /// record (false when its pattern is a mistake: its code is not checked).
    #[inline(never)]
    fn arm_head(
        &mut self,
        arm: ast::MatchArm<'_>,
        subject: Ty,
        arms: &mut Arms,
        statement: bool,
    ) -> bool {
        let mut taken = Taken::default();
        let Some(pat) = self.arm_pattern(arm, subject, arms, &mut taken) else {
            return false;
        };
        let written = self.arm_guard(arm);
        // The pattern's own tests come first, then the `where` [C18].
        let at = arm.pattern().map_or(TextRange::default(), |p| p.range());
        let guard = taken.tests.into_iter().chain(written).reduce(|a, b| Expr {
            kind: ExprKind::Binary(BinOp::And, Box::new(a), Box::new(b)),
            ty: Ty::Bool,
            range: at,
        });
        // As a statement each arm is checked for itself: nothing is wanted of its
        // value, nor of the next arm's.
        if statement {
            arms.value_ty = None;
        }
        arms.arms.push(Arm {
            pat,
            binds: taken.binds,
            guard,
            stmts: Vec::new(),
            value: None,
        });
        true
    }

    /// The `match`, its arms checked.
    #[inline(never)]
    fn match_end(
        &mut self,
        x: Box<Expr>,
        arms: Box<Arms>,
        expected: Option<Ty>,
        range: TextRange,
        statement: bool,
    ) -> Expr {
        self.match_of(*x, arms, expected, range, statement)
    }

    /// An arm's `where`: a `bool`, read with the arm's names in scope. Every arm
    /// takes one but `else` (and `_`), which takes whatever is left [C18].
    fn arm_guard(&mut self, arm: ast::MatchArm<'_>) -> Option<Expr> {
        let node = arm.guard_node()?;
        let rest = arm.pattern().is_some_and(
            |p| matches!(p.kind(), ast::PatternKind::Word(w) if w.text == "else" || w.text == "_"),
        );
        if rest {
            let at = node.tokens().next().map_or(node.range, |t| t.range);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0717",
                    at,
                    "`else` takes whatever the arms above leave, so it has no `where`",
                )
                .help("write the condition inside the arm, or give it a pattern of its own")
            }));
            return None;
        }
        let g = arm.guard()?;
        let cond = self.expr(g, Some(Ty::Bool));
        self.expect(&cond, Ty::Bool, "the condition");
        Some(cond)
    }

    /// What a `match` on `x` is over: a failing call's reasons, or an enum's cases.
    fn match_over(&mut self, x: &Expr, expected: Option<Ty>) -> Option<Box<Arms>> {
        // A value that may be none: its arms match what is inside [dec:235].
        let fails = self.fails_of(x);
        let (optional, ty) = match (fails, x.ty) {
            (None, Ty::Opt(inner)) => (true, *inner),
            _ => (false, x.ty),
        };
        let (en, failing, over) = match (fails, ty) {
            (None, Ty::Enum(e)) => (e, false, Over::Enum),
            (Some(Ty::Enum(err)), _) => (err, true, Over::Enum),
            // A failure whose cases carry values: `.too_poor(need) =>` [A1, A3].
            (Some(Ty::Payload(p)), _) => (0, true, Over::Values(p)),
            (None, Ty::Payload(p)) => (0, false, Over::Values(p)),
            (None, Ty::Entity) => (0, false, Over::Entity),
            (None, Ty::Bool) => (0, false, Over::Bool),
            (None, Ty::Int | Ty::Str) => (0, false, Over::Plain),
            _ => {
                if !x.ty.is_error() {
                    let what = self.a(x.ty);
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0903",
                            x.range,
                            format!("this compiler matches on an enum, an entity, an int, a bool, a string or a call that can fail, and this is {what}"),
                        )
                        .help("compare other values with `if`")
                    }));
                }
                return None;
            }
        };
        let cases = match over {
            Over::Enum => self.cx.prelude.enums[en as usize].cases.clone(),
            Over::Values(p) => p.cases.iter().map(|(n, _)| n.clone()).collect(),
            Over::Bool => vec!["false".to_string(), "true".to_string()],
            Over::Entity | Over::Plain => Vec::new(),
        };
        let narrows = match &x.kind {
            ExprKind::Local(id) => Some(self.locals[id.0 as usize].name.clone()),
            _ => None,
        };
        Some(Box::new(Arms {
            over,
            subject: (String::new(), ty),
            narrows,
            en,
            failing,
            covered: vec![false; cases.len()],
            cases,
            ok_arm: false,
            has_else: false,
            optional,
            none_covered: false,
            inner_all: false,
            value_ty: expected,
            arms: Vec::new(),
            end: None,
        }))
    }

    /// What an arm matches: a case (with a pattern for each of its values, when the
    /// enum's cases carry some), the success of a failing call (bound to a local of
    /// type `subject`), a player or an entity carrying components, a literal, a name
    /// for the whole value, or `else`. `taken` gets the names nested patterns give
    /// and the tests they and literals make [C18]. `None` for a pattern the parser
    /// could not read, or one that is a mistake (reported): its arm's code is not
    /// checked.
    fn arm_pattern(
        &mut self,
        arm: ast::MatchArm<'_>,
        subject: Ty,
        arms: &mut Arms,
        taken: &mut Taken,
    ) -> Option<Pat> {
        let pattern = arm.pattern()?;
        let guarded = arm.guard_node().is_some();
        match pattern.kind() {
            ast::PatternKind::Case(n) => self.case_arm(pattern, n, guarded, arms, taken),
            ast::PatternKind::Typed(n, t) if arms.failing => {
                let ty = t.and_then(|t| self.type_ref(t)).unwrap_or(Ty::Error);
                if !subject.fits(ty) && !ty.is_error() {
                    let (w, h) = (self.a(subject), self.a(ty));
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0711",
                            n.range,
                            format!("the success is {w}, so this arm can't be {h}"),
                        )
                    }));
                }
                if arms.has_else || arms.ok_arm {
                    self.never_runs(n.range, arms.has_else, "the success");
                }
                // A guarded arm may not be taken: the success is still to cover.
                if !guarded {
                    arms.ok_arm = true;
                }
                self.local_name(n);
                let id = self.declare(&n.text, subject, false, n.range, None);
                Some(Pat::Ok(Some(id)))
            }
            ast::PatternKind::Word(w) if w.text == "else" || w.text == "_" => {
                if arms.has_else {
                    self.never_runs(w.range, true, "`else`");
                }
                arms.has_else = true;
                Some(Pat::Else)
            }
            ast::PatternKind::Word(w) if w.text == "true" || w.text == "false" => {
                self.literal_arm(pattern, guarded, arms, taken)
            }
            ast::PatternKind::Literal { .. } => self.literal_arm(pattern, guarded, arms, taken),
            ast::PatternKind::Word(w) if w.text == "none" => self.none_arm(w, guarded, arms),
            // A name alone, small: the whole value, under that name [C18].
            ast::PatternKind::Word(w)
                if w.kind == SyntaxKind::Ident
                    && !w.text.starts_with(|c: char| c.is_ascii_uppercase()) =>
            {
                self.name_arm(w, guarded, arms)
            }
            // A type alone, or a name and its type: what the value is [F2]. An
            // alias is the type it names [F12].
            ast::PatternKind::Word(w) if w.kind == SyntaxKind::Ident => {
                let (written, with) = match self.cx.prelude.alias(&w.text) {
                    Some(a) => (a.base.clone(), a.with.clone()),
                    None => (w.text.clone(), Vec::new()),
                };
                self.type_arm(pattern.range(), None, &written, &with, guarded, arms, taken)
            }
            ast::PatternKind::Type(t) => {
                let (written, with) = self.type_written(t);
                self.type_arm(pattern.range(), None, &written, &with, guarded, arms, taken)
            }
            ast::PatternKind::Typed(n, t) => {
                let (written, with) = t.map(|t| self.type_written(t)).unwrap_or_default();
                self.type_arm(
                    pattern.range(),
                    Some(n),
                    &written,
                    &with,
                    guarded,
                    arms,
                    taken,
                )
            }
            _ => None,
        }
    }

    /// `none =>`: the value matched on isn't there [dec:235]. Only a value that may
    /// be none has the arm.
    fn none_arm(&mut self, w: &SyntaxToken, guarded: bool, arms: &mut Arms) -> Option<Pat> {
        if !arms.optional {
            let (text, what) = (arms.subject.0.clone(), self.a(arms.subject.1));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0718",
                    w.range,
                    format!("`{text}` is {what}, which is always there: it has no `none`"),
                )
                .help("take the arm out")
            }));
            return None;
        }
        if arms.has_else || arms.none_covered {
            self.never_runs(w.range, arms.has_else, "`none`");
        }
        if !guarded {
            arms.none_covered = true;
        }
        Some(Pat::None)
    }

    /// A type as a pattern writes it: its name and the components it must carry,
    /// an alias spelled out [F12].
    fn type_written(&self, t: ast::TypeRef<'_>) -> (String, Vec<String>) {
        let prelude = self.cx.prelude;
        (
            prelude.written_name(t).unwrap_or_default(),
            prelude.with_of(t).into_iter().map(|(w, _)| w).collect(),
        )
    }

    /// `.case`, `.case(p, …)`: a case of the enum the match is over, each of its
    /// values a pattern of its own [A3, C18].
    #[inline(never)]
    fn case_arm(
        &mut self,
        pattern: ast::Pattern<'_>,
        n: &SyntaxToken,
        guarded: bool,
        arms: &mut Arms,
        taken: &mut Taken,
    ) -> Option<Pat> {
        if let Over::Entity | Over::Bool | Over::Plain = arms.over {
            self.no_case_here(pattern.range(), arms);
            return None;
        }
        let Some(i) = arms.cases.iter().position(|c| *c == n.text) else {
            match arms.over {
                Over::Values(p) => {
                    let known: Vec<String> =
                        p.cases.iter().map(|(c, _)| format!("`.{c}`")).collect();
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0207",
                            n.range,
                            format!("`{}` has no case `{}`", p.name, n.text),
                        )
                        .help(format!(
                            "cases of `{}`: {}",
                            p.name,
                            known.join(", ")
                        ))
                    }));
                }
                _ => {
                    self.enum_case(arms.en, n, n.range);
                }
            }
            return Some(Pat::Else);
        };
        let rest = arms.has_else || arms.inner_all;
        if rest || arms.covered[i] {
            self.never_runs(n.range, rest, &format!("`.{}`", n.text));
        }
        let values = pattern.case_values();
        // A guarded arm, or one whose values must be something, may not be
        // taken: its case is still to cover.
        let tests = values
            .as_ref()
            .is_some_and(|vs| vs.iter().any(|v| v.name().is_none()));
        if !guarded && !tests {
            arms.covered[i] = true;
        }
        let Over::Values(p) = arms.over else {
            // A case of a plain enum carries nothing to name.
            if values.is_some_and(|v| !v.is_empty()) {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0714",
                        n.range,
                        format!(
                            "`.{}` carries no values, so this arm can't name any.",
                            n.text
                        ),
                    )
                    .help(format!("write `.{}` alone", n.text))
                }));
            }
            return Some(Pat::Case(i as u16));
        };
        let fields = &p.cases[i].1;
        let Some(values) = values else {
            return Some(Pat::CaseOf {
                case: i as u16,
                binds: Vec::new(),
            });
        };
        self.values_count(n, fields, values.len());
        let mut binds = Vec::new();
        for (v, (field, ty)) in values.iter().zip(fields) {
            self.value_label(*v, field);
            match v.name() {
                Some(name) if v.skipped() => {
                    let _ = name;
                    binds.push(None);
                }
                Some(name) => {
                    self.local_name(name);
                    binds.push(Some(self.declare(&name.text, *ty, false, name.range, None)));
                }
                // What the value must be: kept under a name no source can write,
                // and tested [C18].
                None => {
                    let at = v.pattern.range();
                    let id = self.declare(&format!("{field}#"), *ty, false, at, None);
                    binds.push(Some(id));
                    let value = Expr {
                        kind: ExprKind::Local(id),
                        ty: *ty,
                        range: at,
                    };
                    self.nested_pattern(v.pattern, value, taken);
                }
            }
        }
        Some(Pat::CaseOf {
            case: i as u16,
            binds,
        })
    }

    /// A case's values are named one each, in order.
    fn values_count(&mut self, n: &SyntaxToken, fields: &[(String, Ty)], names: usize) {
        if names == fields.len() {
            return;
        }
        let carries = fields.len();
        self.report(diag(|| {
            let s = |n: usize| if n == 1 { "" } else { "s" };
            Diagnostic::error(
                "P0714",
                n.range,
                format!(
                    "`.{}` carries {carries} value{}, and this arm names {names}.",
                    n.text,
                    s(carries)
                ),
            )
            .help(format!(
                "name each value in order, or skip one with `_`: `.{}({})`",
                n.text,
                fields
                    .iter()
                    .map(|(f, _)| f.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }));
    }

    /// A label says which value this is: it is the value's own name.
    fn value_label(&mut self, v: ast::CaseValue<'_>, field: &String) {
        if let Some(l) = v.label.filter(|l| l.text != *field) {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0714",
                    l.range,
                    format!("the value here is `{field}`, not `{}`.", l.text),
                )
                .help("a case's values are named in order; a label only says which one this is")
                .fix(format!("Change to {field}"), l.range, field.clone())
            }));
        }
    }

    /// A pattern inside a case's value, which `value` reads: a name for it (set in
    /// `taken.binds`), `_`, a literal or a case it must be (a test in `taken.tests`),
    /// a case's own values in turn. Read whichever case the value is: the tests
    /// come in order, so a value's case is tested before its own values are
    /// [C18].
    #[inline(never)]
    fn nested_pattern(&mut self, p: ast::Pattern<'_>, value: Expr, taken: &mut Taken) {
        let at = p.range();
        match p.kind() {
            ast::PatternKind::Name(n) if n.text == "_" => {}
            ast::PatternKind::Name(n) => {
                if value.ty.is_unique() {
                    let what = self.a(value.ty);
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0719",
                            n.range,
                            format!(
                                "this value is {what}, which a pattern inside another can't take"
                            ),
                        )
                        .help("name the value it is in, and take it from there")
                    }));
                    return;
                }
                self.local_name(n);
                let id = self.declare(&n.text, value.ty, false, n.range, None);
                taken.binds.push(Stmt::Let {
                    local: id,
                    init: value,
                    range: n.range,
                });
            }
            ast::PatternKind::Literal { .. } => {
                if let Some(test) = self.literal_test(p, value) {
                    taken.tests.push(test);
                }
            }
            ast::PatternKind::Word(w) if w.text == "true" || w.text == "false" => {
                if let Some(test) = self.literal_test(p, value) {
                    taken.tests.push(test);
                }
            }
            ast::PatternKind::Case(n) => self.nested_case(p, n, value, taken),
            _ => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0719",
                        at,
                        "inside a case's value, a pattern is a name, `_`, a literal or a case",
                    )
                    .help("name the value, and match it in the arm")
                }));
            }
        }
    }

    /// `.case`, `.case(p, …)` inside a case's value: the value is that case of
    /// its enum.
    fn nested_case(
        &mut self,
        p: ast::Pattern<'_>,
        n: &SyntaxToken,
        value: Expr,
        taken: &mut Taken,
    ) {
        let at = p.range();
        let (cases, payload): (
            Vec<String>,
            Option<crate::ty::Interned<crate::ty::PayloadTy>>,
        ) = match value.ty {
            Ty::Enum(e) => (self.cx.prelude.enums[e as usize].cases.clone(), None),
            Ty::Payload(pl) => (pl.cases.iter().map(|(c, _)| c.clone()).collect(), Some(pl)),
            Ty::Error => return,
            other => {
                let what = self.a(other);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0711",
                        at,
                        format!("this value is {what}, so it can't be a case"),
                    )
                }));
                return;
            }
        };
        let Some(i) = cases.iter().position(|c| *c == n.text) else {
            let en = value.ty.name(&self.cx);
            let known: Vec<String> = cases.iter().map(|c| format!("`.{c}`")).collect();
            self.report(diag(|| {
                Diagnostic::error("P0207", n.range, format!("`{en}` has no case `{}`", n.text))
                    .help(format!("cases of `{en}`: {}", known.join(", ")))
            }));
            return;
        };
        let values = p.case_values();
        taken.tests.push(Expr {
            kind: ExprKind::CaseIs {
                value: Box::new(value.clone()),
                case: i as u16,
            },
            ty: Ty::Bool,
            range: at,
        });
        let Some(pl) = payload else {
            if values.is_some_and(|v| !v.is_empty()) {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0714",
                        n.range,
                        format!(
                            "`.{}` carries no values, so this pattern can't name any.",
                            n.text
                        ),
                    )
                    .help(format!("write `.{}` alone", n.text))
                }));
            }
            return;
        };
        let fields = &pl.cases[i].1;
        let Some(values) = values else { return };
        self.values_count(n, fields, values.len());
        for (j, (v, (field, ty))) in values.iter().zip(fields).enumerate() {
            self.value_label(*v, field);
            let read = Expr {
                kind: ExprKind::CaseField {
                    value: Box::new(value.clone()),
                    case: i as u16,
                    index: j as u16,
                },
                ty: *ty,
                range: v.pattern.range(),
            };
            self.nested_pattern(v.pattern, read, taken);
        }
    }

    /// `value == literal`, the literal of `value`'s type: an int, a bool or a
    /// string [C18]. `None` when it is a mistake (reported).
    fn literal_test(&mut self, p: ast::Pattern<'_>, value: Expr) -> Option<Expr> {
        let at = p.range();
        let lit = match p.kind() {
            ast::PatternKind::Literal { neg, token } => {
                if neg && token.kind == SyntaxKind::Int {
                    // Read with its sign: the smallest int's digits alone are one
                    // too big for an int.
                    let digits: String = token.text.chars().filter(|c| *c != '_').collect();
                    match format!("-{digits}").parse::<i64>() {
                        Ok(n) => (Const::Int(n), Ty::Int),
                        Err(_) => {
                            let text = token.text.clone();
                            self.report(diag(|| {
                                Diagnostic::error(
                                    "P0302",
                                    at,
                                    format!("`-{text}` is too small for an int"),
                                )
                            }));
                            return None;
                        }
                    }
                } else {
                    let (c, ty) = crate::items::literal(token, &mut self.diags)?;
                    let interpolates = token.kind == SyntaxKind::Str
                        && patina_syntax::ast::string_parts(token)
                            .iter()
                            .any(|p| !matches!(p, patina_syntax::ast::StrPart::Text(_)));
                    if interpolates {
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0719",
                                at,
                                "a pattern's text is written out: it can't hold a `{…}`",
                            )
                            .help("compare text that is worked out with `if`")
                        }));
                        return None;
                    }
                    match c {
                        Const::Float(b) if neg => (Const::float(-f64::from_bits(b)), ty),
                        other => (other, ty),
                    }
                }
            }
            ast::PatternKind::Word(w) => (Const::Bool(w.text == "true"), Ty::Bool),
            _ => return None,
        };
        let (c, ty) = lit;
        let fits = match value.ty {
            Ty::Error => return None,
            Ty::Int => ty == Ty::Int,
            Ty::Bool => ty == Ty::Bool,
            Ty::Str => ty == Ty::Str,
            _ => false,
        };
        if !fits {
            let (w, h) = (self.a(value.ty), self.a(ty));
            let float = ty.is_floating() && value.ty.is_floating();
            self.report(diag(|| {
                let d = Diagnostic::error(
                    "P0711",
                    at,
                    format!("this value is {w}, so it can't be {h}"),
                );
                if float {
                    d.help("a pattern is an int, a bool or a string: compare a float with `if`")
                } else {
                    d
                }
            }));
            return None;
        }
        Some(Expr {
            kind: ExprKind::Binary(BinOp::Eq, Box::new(value), Box::new(const_expr(&c, ty, at))),
            ty: Ty::Bool,
            range: at,
        })
    }

    /// A literal at the top: `3 =>`, `"north" =>`, `true =>`. A bool's are its
    /// two cases; any other's is the whole value tested [C18].
    #[inline(never)]
    fn literal_arm(
        &mut self,
        pattern: ast::Pattern<'_>,
        guarded: bool,
        arms: &mut Arms,
        taken: &mut Taken,
    ) -> Option<Pat> {
        let at = pattern.range();
        if let (Over::Bool, ast::PatternKind::Word(w)) = (arms.over, pattern.kind()) {
            let i = usize::from(w.text == "true");
            let rest = arms.has_else || arms.inner_all;
            if rest || arms.covered[i] {
                self.never_runs(at, rest, &format!("`{}`", w.text));
            }
            if !guarded {
                arms.covered[i] = true;
            }
            return Some(Pat::Case(i as u16));
        }
        if !matches!(arms.over, Over::Plain | Over::Bool) {
            self.no_literal_here(at, arms);
            return None;
        }
        if arms.has_else || arms.inner_all {
            self.never_runs(at, true, "");
        }
        let ty = arms.subject.1;
        let id = self.declare("match#", ty, false, at, None);
        let value = Expr {
            kind: ExprKind::Local(id),
            ty,
            range: at,
        };
        let test = self.literal_test(pattern, value)?;
        taken.tests.push(test);
        Some(Pat::Bind(Some(id)))
    }

    /// A small name alone: the whole value, under it [C18]. Unguarded, it takes
    /// whatever is left, as `else` does.
    #[inline(never)]
    fn name_arm(&mut self, w: &SyntaxToken, guarded: bool, arms: &mut Arms) -> Option<Pat> {
        if arms.failing {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0716",
                    w.range,
                    "a call that can fail is matched by its success (`coins: Coins`), its cases and `else`",
                )
                .help("name the success with its type: `found: Thing =>`")
            }));
            return None;
        }
        if arms.has_else || arms.inner_all {
            self.never_runs(w.range, true, "");
        }
        if !guarded {
            if arms.optional {
                arms.inner_all = true;
            } else {
                arms.has_else = true;
            }
        }
        self.local_name(w);
        let id = self.declare(&w.text, arms.subject.1, false, w.range, None);
        Some(Pat::Bind(Some(id)))
    }

    /// An arm that says what the value is by a type: `Player =>`, `who: Player =>`,
    /// `Entity with Effects =>`, `foe: Entity with Effects =>`. Only an entity is
    /// matched so: as a player, or as any entity, with the components it carries
    /// [F2, C18].
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn type_arm(
        &mut self,
        at: TextRange,
        name: Option<&SyntaxToken>,
        written: &str,
        with: &[String],
        guarded: bool,
        arms: &mut Arms,
        taken: &mut Taken,
    ) -> Option<Pat> {
        let Over::Entity = arms.over else {
            let (text, what) = (arms.subject.0.clone(), self.a(arms.subject.1));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0716",
                    at,
                    format!("Only an entity can be matched by type, and `{text}` is {what}."),
                )
                .help("match an enum's value by its cases: `.case =>`")
            }));
            return None;
        };
        let ty = match written {
            "Player" => Ty::Player,
            "Entity" => Ty::Entity,
            _ => {
                self.entity_arm(at, arms);
                return None;
            }
        };
        let known = self.known_components(with, at);
        // An arm that is any entity at all takes whatever is left, as `else` does.
        let all = ty == Ty::Entity && with.is_empty();
        let rest = arms.has_else || arms.inner_all;
        if rest || (ty == Ty::Player && arms.ok_arm) {
            let what = if ty == Ty::Player {
                "a player"
            } else {
                "an entity"
            };
            self.never_runs(at, rest, what);
        }
        let unguarded = !guarded && with.is_empty();
        match ty {
            Ty::Player if unguarded => arms.ok_arm = true,
            Ty::Entity if all && !guarded && arms.optional => arms.inner_all = true,
            Ty::Entity if all && !guarded => arms.has_else = true,
            _ => {}
        }
        // Inside the arm the value is the arm's type: under the arm's own name, or
        // the name matched on ("matching on a name narrows it"). A `with` needs
        // one to test, so it gets one no source can write.
        let local = match (name, arms.narrows.clone()) {
            (Some(n), _) => {
                self.local_name(n);
                Some(self.declare(&n.text, ty, false, n.range, None))
            }
            (None, Some(narrowed)) => Some(self.declare(&narrowed, ty, false, at, None)),
            (None, None) if !with.is_empty() => Some(self.declare("match#", ty, false, at, None)),
            (None, None) => None,
        };
        if let (Some(id), false) = (local, with.is_empty()) {
            if known {
                taken.tests.push(Expr {
                    kind: ExprKind::Has {
                        value: Box::new(Expr {
                            kind: ExprKind::Local(id),
                            ty,
                            range: at,
                        }),
                        with: with.to_vec(),
                    },
                    ty: Ty::Bool,
                    range: at,
                });
            }
            // What it carries is reachable in the arm.
            self.withs.push((id, with.to_vec(), at.end));
        }
        Some(match ty {
            Ty::Player => Pat::Player(local),
            _ => Pat::Bind(local),
        })
    }

    /// Whether each of `with` is a component of the mod (reported when not): a
    /// pattern tests for the mod's own [F2].
    fn known_components(&mut self, with: &[String], at: TextRange) -> bool {
        let mut ok = true;
        for w in with {
            // A part of the engine's an entity may have (`Brain`) is tested as a
            // component is [F12].
            if self.component_named(w).is_none()
                && !crate::items::host_part(self.cx.prelude, w)
                && !self.alias_says(w)
            {
                ok = false;
                let w = w.clone();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0201",
                        at,
                        format!("there is no component `{w}` in this mod"),
                    )
                    .help("a pattern's `with` names the mod's own components")
                }));
            }
        }
        ok
    }

    /// An arm over an entity that is neither a type, a name nor `else`.
    fn entity_arm(&mut self, at: TextRange, arms: &Arms) {
        let text = arms.subject.0.clone();
        self.report(diag(|| {
            Diagnostic::error(
                "P0716",
                at,
                format!(
                    "`{text}` is an entity: its arms are `Player`, `Entity` (with what it carries) and `else` in this compiler."
                ),
            )
            .help("as in `match target { Player => 2s  foe: Entity with Enemy => 3s  else => 5s }`")
        }));
    }

    /// A case where the value has none: an entity, a bool, an int or a string.
    fn no_case_here(&mut self, at: TextRange, arms: &Arms) {
        if let Over::Entity = arms.over {
            self.entity_arm(at, arms);
            return;
        }
        let (text, what) = (arms.subject.0.clone(), self.a(arms.subject.1));
        self.report(diag(|| {
            Diagnostic::error(
                "P0716",
                at,
                format!("`{text}` is {what}, which has no cases: match it by its values"),
            )
            .help("as in `match count { 0 => …  1 => …  else => … }`")
        }));
    }

    /// A literal where the value is an enum, an entity or a failing call.
    fn no_literal_here(&mut self, at: TextRange, arms: &Arms) {
        let (text, what) = (arms.subject.0.clone(), self.a(arms.subject.1));
        self.report(diag(|| {
            Diagnostic::error(
                "P0711",
                at,
                format!("`{text}` is {what}, so an arm can't be a literal"),
            )
            .help("an int, a bool or a string is matched by its values")
        }));
    }

    /// An arm no value ever reaches: its case is matched by an arm above, or an
    /// `else` above takes everything left.
    fn never_runs(&mut self, at: TextRange, after_else: bool, what: &str) {
        let why = if after_else {
            "the `else` above takes everything left".to_string()
        } else {
            format!("{what} is matched by an arm above")
        };
        self.report(diag(|| {
            Diagnostic::error("P0713", at, format!("this arm can never run: {why}"))
                .help("take it out, or move it above the arm that takes its values")
        }));
    }

    /// An arm's body, of a `match` or a `wait first`: its statements (into `stmts`),
    /// and its value when it gives one. The first arm's type is what the later arms
    /// are checked against (a bare `0` or `.case` there takes it), kept in `want`.
    fn arm_body(
        &mut self,
        body: Option<ast::ArmBody<'_>>,
        want: &mut Option<Ty>,
        stmts: &mut Vec<Stmt>,
        value: bool,
    ) -> Option<Expr> {
        match body {
            // A `match` used as a value gives each branch's last expression [O2]:
            // `{ n += 1; n }`. A block that ends otherwise is statements, as before.
            Some(ast::ArmBody::Block(b)) if value && ends_in_value(b) => {
                return Some(self.arm_value_block(b, want, stmts));
            }
            Some(ast::ArmBody::Block(b)) => *stmts = self.block(b),
            Some(ast::ArmBody::Return(r)) => self.arm_exit(AS::Return(r), stmts),
            Some(ast::ArmBody::Fail(f)) => self.arm_exit(AS::Fail(f), stmts),
            Some(ast::ArmBody::Continue(c)) => self.arm_exit(AS::Continue(c), stmts),
            Some(ast::ArmBody::Break(b)) => self.arm_exit(AS::Break(b), stmts),
            // `.waiting => if c { … }`: an `if` with no `else` is a statement.
            Some(ast::ArmBody::Expr(e)) if matches!(e.kind(), AK::If(i) if i.else_branch().is_none()) => {
                self.arm_if(e, stmts)
            }
            Some(ast::ArmBody::Expr(e)) => return Some(self.arm_value(e, want)),
            None => {}
        }
        None
    }

    /// A block arm of a `match` used as a value: its statements, and its last
    /// expression's value [O2]. Out of line, so a nested `match` costs the stack no
    /// more than it did (review S6).
    #[inline(never)]
    fn arm_value_block(
        &mut self,
        b: ast::Block<'_>,
        want: &mut Option<Ty>,
        stmts: &mut Vec<Stmt>,
    ) -> Expr {
        let (st, v) = self.value_block(b, *want);
        *stmts = st;
        if want.is_none() && !matches!(v.ty, Ty::Error | Ty::Unit | Ty::None) {
            *want = Some(v.ty);
        }
        v
    }

    /// An arm that is a way out: `=> return`, `=> fail .x`.
    fn arm_exit(&mut self, exit: AS<'_>, stmts: &mut Vec<Stmt>) {
        stmts.extend(self.stmt(exit));
    }

    /// An arm that is a value.
    fn arm_value(&mut self, e: ast::Expr<'_>, want: &mut Option<Ty>) -> Expr {
        let v = self.expr(e, *want);
        if want.is_none() && !matches!(v.ty, Ty::Error | Ty::Unit | Ty::None) {
            *want = Some(v.ty);
        }
        v
    }

    /// An arm that is an `if` with no `else`: a statement.
    fn arm_if(&mut self, e: ast::Expr<'_>, stmts: &mut Vec<Stmt>) {
        let AK::If(i) = e.kind() else {
            return;
        };
        let cond = match i.cond() {
            Some(c) => self.expr(c, Some(Ty::Bool)),
            None => error_expr(e.range()),
        };
        self.expect(&cond, Ty::Bool, "the condition");
        let then = i.then_block().map(|b| self.block(b)).unwrap_or_default();
        stmts.push(Stmt::If {
            cond,
            then,
            otherwise: Vec::new(),
            range: e.range(),
        });
    }

    /// The `match` on `x` with its checked arms: every case is covered, and it gives
    /// a value when every arm does.
    fn match_of(
        &mut self,
        x: Expr,
        arms: Box<Arms>,
        expected: Option<Ty>,
        range: TextRange,
        statement: bool,
    ) -> Expr {
        let Arms {
            over,
            subject,
            en,
            failing,
            cases,
            covered,
            ok_arm,
            has_else,
            optional,
            none_covered,
            inner_all,
            mut arms,
            end,
            ..
        } = *arms;
        // The quick fix that adds the arms a match lacks, each doing nothing yet [O1].
        let add_arms = |d: Diagnostic, title: String, patterns: &[String]| match &end {
            Some(end) if !patterns.is_empty() => {
                d.fix(title, TextRange::empty(end.at), end.text(patterns))
            }
            _ => d,
        };
        let add_else = |d: Diagnostic| add_arms(d, "Add `else => {}`".into(), &["else".into()]);
        // What has no fixed set of cases needs `else`: an entity, and an enum of
        // another mod, which may add a case later [O1].
        // An area may gain shapes later, as cases of its own [world-fill]: the
        // engine's, not a mod's own enum of the name.
        let area = matches!(over, Over::Values(p)
            if self.cx.prelude.host_ty("Area") == Some(Ty::Payload(p)));
        let theirs = match over {
            Over::Enum => Some(self.cx.prelude.enum_name(en)),
            Over::Values(p) => Some(p.name.clone()),
            Over::Entity | Over::Bool | Over::Plain => None,
        }
        .filter(|name| self.cx.prelude.is_foreign(name) || area);
        if let (false, Over::Entity | Over::Plain) = (has_else || inner_all, over) {
            let text = subject.0;
            let any = match subject.1 {
                Ty::Entity => "any entity".to_string(),
                other => format!("any {}", other.name(&self.cx)),
            };
            self.report(diag(|| {
                add_else(
                    Diagnostic::error(
                        "P0712",
                        range,
                        format!("this match needs `else`: `{text}` can be {any}"),
                    )
                    .help("`else => …` takes whatever no arm above does"),
                )
            }));
        } else if let (false, Some(name)) = (has_else || inner_all, theirs) {
            let said = match area {
                true => "an `Area` may gain shapes later, each a case of its own: this match needs `else`.".to_string(),
                false => format!(
                    "`{name}` belongs to `{}`, which may add a case later: this match needs `else`.",
                    self.cx.prelude.mod_of(&name)
                ),
            };
            self.report(diag(|| {
                add_else(
                    Diagnostic::error("P0715", range, said)
                        .help("`else => {}` says the rest do nothing"),
                )
            }));
        } else if !has_else {
            let dot = if matches!(over, Over::Bool) { "" } else { "." };
            let mut missing: Vec<String> = cases
                .iter()
                .zip(&covered)
                .filter(|(_, c)| !**c && !inner_all)
                .map(|(n, _)| format!("`{dot}{n}`"))
                .collect();
            if failing && !ok_arm {
                missing.insert(0, "the success".into());
            }
            if optional && !none_covered {
                missing.insert(0, "`none`".into());
            }
            if !missing.is_empty() {
                // A case whose only arms have a `where` may still reach no arm.
                let guarded: Vec<String> = arms
                    .iter()
                    .filter(|a| a.guard.is_some())
                    .filter_map(|a| match a.pat {
                        Pat::Case(c) | Pat::CaseOf { case: c, .. } => cases.get(c as usize),
                        _ => None,
                    })
                    .map(|n| format!("`{dot}{n}`"))
                    .filter(|n| missing.contains(n))
                    .collect();
                self.report(diag(|| {
                    // An arm for `none` and each case left; the success is named by
                    // the writer.
                    let mut patterns: Vec<String> = Vec::new();
                    if optional && !none_covered {
                        patterns.push("none".into());
                    }
                    patterns.extend(
                        cases
                            .iter()
                            .zip(&covered)
                            .filter(|(_, c)| !**c && !inner_all)
                            .map(|(n, _)| format!("{dot}{n}")),
                    );
                    let title = match patterns.as_slice() {
                        [one] => format!("Add an arm for `{one}`"),
                        _ => "Add the missing arms".to_string(),
                    };
                    let d = add_arms(
                        Diagnostic::error(
                            "P0712",
                            range,
                            format!("this match doesn't cover {}", missing.join(", ")),
                        ),
                        title,
                        &patterns,
                    );
                    match guarded.first() {
                        Some(n) => d.help(format!(
                            "{n}'s arm has a `where`, so it may not be taken: add an arm for the rest of {n}, or `else`"
                        )),
                        None => d.help(
                            "every match covers every case; `else => {}` says the rest do nothing",
                        ),
                    }
                }));
            }
        }
        // A value when it is used as one and every arm gives one; an arm that leaves
        // the body instead (`=> return`) gives none and needs none.
        let gives = !statement
            && arms.iter().any(|a| a.value.is_some())
            && arms
                .iter()
                .all(|a| a.value.is_some() || arm_leaves(&a.stmts));
        let ty = if gives {
            self.join(arms.iter_mut().filter_map(|a| a.value.as_mut()), expected)
        } else {
            for a in &mut arms {
                if let Some(v) = a.value.take() {
                    a.stmts.push(Stmt::Expr(v));
                }
            }
            Ty::Unit
        };
        Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(x),
                arms,
            },
            ty,
            range,
        }
    }

    fn enum_case(&mut self, id: u16, n: &SyntaxToken, range: TextRange) -> Expr {
        let cases = &self.cx.prelude.enums[id as usize].cases;
        match cases.iter().position(|c| *c == n.text) {
            Some(i) => Expr {
                kind: ExprKind::EnumCase(id, i as u16),
                ty: Ty::Enum(id),
                range,
            },
            None => {
                let name = self.cx.prelude.enum_name(id);
                let mut d = Diagnostic::error(
                    "P0207",
                    n.range,
                    format!("`{name}` has no case `{}`", n.text),
                );
                if let Some(c) = closest(&n.text, cases.iter().map(String::as_str)) {
                    d = d.help(format!("did you mean `{c}`?")).fix(
                        format!("change it to `{c}`"),
                        n.range,
                        c.to_string(),
                    );
                }
                self.diags.push(d);
                error_expr(range)
            }
        }
    }

    /// `self` in a component's code: the whole component, as `entity.Door` is. It
    /// is kept (`var kept: Door? = none`, a list of them), and handed where a
    /// trait the component offers is wanted, as the thing of it on this entity
    /// (the member entry of docs/decisions.md). Its members are still read by
    /// their bare names (`self.clicks` is P0204, [`Self::member_through_self`]).
    #[inline(never)]
    fn self_value(&mut self, t: &SyntaxToken, expected: Option<Ty>, range: TextRange) -> Expr {
        if !self.component.is_attached()
            || self.component.client.is_some()
            || self.component.glue_for.is_some()
        {
            let client = self.component.client.is_some();
            self.report(diag(|| {
                let d = Diagnostic::error("P0204", t.range, "`self` is a component's own code's");
                if client {
                    d.help("client code reads its own members by their bare names, and hands no component on")
                } else {
                    d.help("`self` stands for the whole component in a component's code: here there is none")
                }
            }));
            return error_expr(range);
        }
        let me = Box::new(Expr {
            kind: ExprKind::SelfEntity,
            ty: Ty::Entity,
            range,
        });
        let want = expected.map(|w| w.inner().unwrap_or(w));
        if let Some(Ty::Thing(tr)) = want
            && self.component.offers.iter().any(|(o, _)| *o == tr)
            && let Some(key) = self.cx.prelude.component_keys.get(&self.component.name)
        {
            return Expr {
                kind: ExprKind::OwnThing {
                    entity: me,
                    offer: patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET),
                },
                ty: Ty::Thing(tr),
                range,
            };
        }
        remote_of(me, self.comp_index, range)
    }

    /// `self.clicks`, read, changed or called: a member is used by its bare name,
    /// and `self` only hands the whole component on (P0204). True when said.
    fn member_through_self(&mut self, base: ast::Expr<'_>, member: &SyntaxToken) -> bool {
        let AK::Name(t) = base.kind() else {
            return false;
        };
        if t.text != "self" || self.lookup("self").is_some() {
            return false;
        }
        let name = member.text.clone();
        self.report(diag(|| {
            Diagnostic::error("P0204", t.range, "members are used by their bare name").help(
                format!(
                    "write `{name}`, not `self.{name}`: `self` only passes the whole component"
                ),
            )
        }));
        true
    }

    /// Out of line: inlined, its locals would sit in every expression's frame.
    #[inline(never)]
    fn name(&mut self, t: &SyntaxToken, range: TextRange) -> Expr {
        let expected = self.name_wants.take();
        if self.old.as_deref() == Some(t.text.as_str()) && self.lookup(&t.text).is_none() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0965",
                    t.range,
                    format!(
                        "`{0}` is the older copy: read one of its vars, as in `{0}.time_left`",
                        t.text
                    ),
                )
                .help("an older copy is read one var at a time, and any of them may be missing")
            }));
            return error_expr(range);
        }
        if let Some(id) = self.lookup(&t.text) {
            // A closure a `let` keeps is no value: it goes where a list function
            // takes one [T2].
            if self.kept.iter().any(|(k, _)| *k == id) {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0914",
                        t.range,
                        format!(
                            "`{}` is a closure: it is given where a list function takes one",
                            t.text
                        ),
                    )
                    .help(format!("as in `foes.filter({})`", t.text))
                }));
                return error_expr(range);
            }
            let ty = self.locals[id.0 as usize].ty;
            return Expr {
                kind: ExprKind::Local(id),
                ty,
                range,
            };
        }
        if let Some((i, v)) = self.component.var(&t.text) {
            return Expr {
                kind: ExprKind::Var(i),
                ty: self.var_ty(v),
                range,
            };
        }
        if let Some((i, s)) = self.component.setting(&t.text) {
            return Expr {
                kind: ExprKind::Setting(i),
                ty: s.ty,
                range,
            };
        }
        if let Some((_, n)) = self.component.need(&t.text) {
            return match self
                .cx
                .components
                .iter()
                .position(|c| c.name == n.component)
            {
                Some(ci) => Expr {
                    kind: ExprKind::Need(ci as u16),
                    ty: Ty::Component(ci as u16),
                    range,
                },
                // The container a block's cell hosts: `block.Inventory` [B3].
                None if self.component.is(KindClass::PerHandle)
                    && crate::items::block_part(self.cx.prelude, &n.component) =>
                {
                    let prelude = self.cx.prelude;
                    match (
                        prelude.host_ty("ThisBlock"),
                        prelude.global("block").cloned(),
                    ) {
                        (Some(this), Some(g)) => {
                            match prelude.member(this, &n.component).cloned() {
                                Some(m) => Expr {
                                    kind: ExprKind::HostCall {
                                        binding: m.id,
                                        receiver: Box::new(Expr {
                                            kind: ExprKind::HostCall {
                                                binding: g.id,
                                                receiver: Box::new(Expr {
                                                    kind: ExprKind::Error,
                                                    ty: Ty::Unit,
                                                    range,
                                                }),
                                                args: Vec::new(),
                                                missing: None,
                                            },
                                            ty: g.result,
                                            range,
                                        }),
                                        args: Vec::new(),
                                        missing: None,
                                    },
                                    ty: m.result,
                                    range,
                                },
                                None => error_expr(range),
                            }
                        }
                        _ => error_expr(range),
                    }
                }
                // Something of the host's the entity has: its own (`mover` is
                // `entity.PathFollower`).
                None => match self.cx.prelude.member(Ty::Entity, &n.component).cloned() {
                    Some(m) if crate::items::host_part(self.cx.prelude, &n.component) => Expr {
                        kind: ExprKind::HostCall {
                            binding: m.id,
                            receiver: Box::new(Expr {
                                kind: ExprKind::SelfEntity,
                                ty: Ty::Entity,
                                range,
                            }),
                            args: Vec::new(),
                            missing: None,
                        },
                        ty: m.result,
                        range,
                    },
                    // No such component: the `needs` line's error (the mod-level
                    // check).
                    _ => error_expr(range),
                },
            };
        }
        // A struct's function reads its fields by their bare names [A4].
        if let Some(Ty::Struct(s)) = self.self_struct()
            && let Some((index, ty)) = s.field(&t.text)
            && let Some(me) = self.lookup("self")
        {
            return Expr {
                kind: ExprKind::Field {
                    base: Box::new(Expr {
                        kind: ExprKind::Local(me),
                        ty: Ty::Struct(s),
                        range,
                    }),
                    index,
                },
                ty,
                range,
            };
        }
        // A constant written at the top of a file [D4]: its value, in place. A
        // component's own member of the name is closer, and found above.
        if let Some(c) = self.top_const(&t.text) {
            return const_expr(&c.init, c.ty, range);
        }
        // `block` is the block a block's code runs for [B1]: anywhere else it is a
        // name like any other.
        if t.text == "block" && !self.component.is(KindClass::PerHandle) {
            self.unknown_name(t);
            return error_expr(range);
        }
        // A team kind's component names the team it is on: `team` (its entity's
        // lasting id) [base-lib-4; the owner's Sides decision: a team's members have
        // one owner, its kind's component].
        if t.text == "team"
            && self.lookup("team").is_none()
            && self.component.is_attached()
            && self.own_team_kind()
            && let Some(ty) = self.cx.prelude.host_ty("Team")
        {
            return Expr {
                kind: ExprKind::OwnTeam,
                ty,
                range,
            };
        }
        // `item` is the stack an item's code runs for [O6; items-1]: anywhere else it
        // is a name like any other.
        if t.text == "item"
            && !self.component.is(KindClass::PerHandleWithState)
            && self.lookup("item").is_none()
            && !self.component.vars.iter().any(|v| v.name == "item")
            && !self.component.settings.iter().any(|v| v.name == "item")
            && !self.component.needs.iter().any(|v| v.name == "item")
        {
            self.unknown_name(t);
            return error_expr(range);
        }
        // An item's code runs for a stack its holder holds: `holder` is the holder,
        // `item` the stack; the stack is no entity [items-1].
        if t.text == "entity" && self.component.is(KindClass::PerHandleWithState) {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0465",
                    t.range,
                    "an item is not an entity: `holder` is who holds it, and `item` the stack",
                )
                .fix("change it to `holder`", t.range, "holder")
            }));
            return error_expr(range);
        }
        if t.text == "holder" && self.component.is(KindClass::PerHandleWithState) {
            return Expr {
                kind: ExprKind::SelfEntity,
                ty: Ty::Entity,
                range,
            };
        }
        if (t.text == "entity" || t.text == "holder") && self.component.is(KindClass::PerHandle) {
            let name = self.holder_name();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0465",
                    t.range,
                    format!("a block is not an entity: `block` is the {name} this code runs for"),
                )
            }));
            return error_expr(range);
        }
        // A component a block needs is kept on the block's cell, and runs there:
        // it has no entity [B3; blocks-1b].
        if (t.text == "entity" || t.text == "holder")
            && self.component.is_attached()
            && let Some(b) = self.cx.components.iter().find(|c| {
                c.is(KindClass::PerHandle)
                    && c.needs.iter().any(|n| n.component == self.component.name)
            })
        {
            let (held, block) = (self.component.name.clone(), b.name.clone());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0465",
                    t.range,
                    format!("`{held}` is kept on `{block}`'s cell, and a block is not an entity: its code has no `{}`", t.text),
                )
            }));
            return error_expr(range);
        }
        // A gizmo's code is about an entity with its component [E5].
        if (t.text == "entity" || t.text == "holder")
            && !self.component.is_attached()
            && !self.component.is(KindClass::AttachmentFor)
        {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0441",
                    t.range,
                    if self.component.is_free() {
                        format!(
                            "a function at the top of a file computes only, so it has no `{}`",
                            t.text
                        )
                    } else {
                        format!(
                            "`{}` computes only, so it has no `{}`",
                            self.holder_name(),
                            t.text
                        )
                    },
                )
                .help("pass what it needs as a parameter")
            }));
            return error_expr(range);
        }
        // `holder` is whoever carries the component: for a component on a body,
        // that body; for one on an item (O6), the player holding it [decided under
        // the owner's delegation, 2026-11-11].
        if t.text == "entity" || t.text == "holder" {
            return Expr {
                kind: ExprKind::SelfEntity,
                ty: Ty::Entity,
                range,
            };
        }
        if t.text == "none" {
            return Expr {
                kind: ExprKind::None,
                ty: Ty::None,
                range,
            };
        }
        // A team's component where a `TeamKind` is wanted: its kind, keyed like the
        // component (`player.team(Party)`) [M6; rung 13].
        if expected.is_some()
            && self.cx.prelude.component_keys.contains_key(&t.text)
            && let Some(e) = self.team_kind_named(t, expected, range)
        {
            return e;
        }
        // A value the host names on its own: `world`, `Side`.
        if let Some(g) = self.cx.prelude.global(&t.text).cloned() {
            // s2: `cell` works out a block; the stroke is `on stroke`'s [E3, E4].
            if self.cell && g.target.as_deref() == Some(crate::editor::EDIT) {
                self.edit_in_cell(t.range);
                return error_expr(range);
            }
            let missing = self.missing(&g, t.range);
            return Expr {
                kind: ExprKind::HostCall {
                    binding: g.id,
                    receiver: Box::new(Expr {
                        kind: ExprKind::Error,
                        ty: Ty::Unit,
                        range,
                    }),
                    args: Vec::new(),
                    missing,
                },
                ty: g.result,
                range,
            };
        }
        if t.text == "self" {
            return self.self_value(t, expected, range);
        }
        // `say_three` where a value goes: a function is called, not handed over.
        if let Some((_, f)) = self.component.func(&t.text) {
            let takes_nothing = f.params.is_empty();
            let name = t.text.as_str();
            self.report(diag(|| {
                let call = if takes_nothing {
                    format!("{name}()")
                } else {
                    format!("{name}(…)")
                };
                let d = Diagnostic::error(
                    "P0224",
                    t.range,
                    format!("`{name}` is a function: call it with `{call}`"),
                );
                if takes_nothing {
                    d.fix(format!("call `{call}`"), t.range, call.clone())
                } else {
                    d
                }
            }));
            return error_expr(range);
        }
        self.unknown_name(t);
        error_expr(range)
    }

    /// The unfiltered `Entity` handler parameter `e` names, if it is one.
    fn unfiltered_param(&self, e: &Expr) -> Option<LocalId> {
        let ExprKind::Local(id) = e.kind else {
            return None;
        };
        (self.kind == BodyKind::Handler
            && e.ty == Ty::Entity
            && (id.0 as usize) < self.locals.len())
        .then_some(id)
        .filter(|id| {
            self.locals[id.0 as usize].ty == Ty::Entity
                && self.scopes[0].iter().any(|(_, x)| x == id)
        })
    }

    /// `receiver.name`, called with `args` when `call` is given. What the name is, is
    /// worked out in a function of its own; only the kinds of call code nests in are
    /// told apart here, the rest in [`Self::member_rest`]: `member` is a level of
    /// every nested call on a value, and each arm's call grows its frame (call K).
    fn member(
        &mut self,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        match self.member_of(&receiver, n, call.is_some()) {
            MemberOf::HolderFn(ci) => self.holder_call(ci, receiver, n, call, range, how),
            MemberOf::Host(member) => self.host_member(receiver, member, n, call, range, how),
            // A dependency's component the run needs (`hinge.toggle()`): its function
            // on this entity, through the host, as on another entity [K2a].
            MemberOf::Component(ci) if self.cx.components[ci as usize].foreign.is_some() => {
                let me = Box::new(Expr {
                    kind: ExprKind::SelfEntity,
                    ty: Ty::Entity,
                    range: receiver.range,
                });
                self.remote_call(me, ci, n, call, range, how)
            }
            MemberOf::Component(ci) => self.component_call(ci, n, call, range, how),
            m => self.member_rest(m, receiver, n, call, range, how),
        }
    }

    /// [`Self::member`] for the other kinds of member.
    #[inline(never)]
    fn member_rest(
        &mut self,
        m: MemberOf,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        match m {
            MemberOf::HolderFn(_) | MemberOf::Host(_) | MemberOf::Component(_) => {
                unreachable!("told apart in `member`")
            }
            // A setting that points at a placed thing carrying a component (`let hill:
            // Zone`, the mod's or a dependency's): the component's function, or its
            // `pub var` read, on that thing (`hill.only_team(Side)`) [K2d; base-lib-4].
            // Told apart in `member_of` and handled here (call K): `member` is a level
            // of every nested call on a value.
            MemberOf::Carried(ci) => self.carried_call(receiver, ci, n, call, range, how),
            MemberOf::Destroy => self.destroy(receiver, call.unwrap_or(&[]), range),
            MemberOf::Field(index, ty) => {
                if let Ty::Struct(s) = receiver.ty {
                    self.deprecated_member(&s.name.clone(), &n.text, n.range);
                }
                field_of(receiver, index, ty, range)
            }
            MemberOf::Script(index) => {
                self.script_call(receiver, index, n, call.unwrap_or_default(), range)
            }
            MemberOf::Place => self.vec_member(receiver, n, range),
            MemberOf::VecCall => self.vec_call(receiver, n, call.unwrap_or_default(), range),
            MemberOf::Remote(ci) => self.remote_call(receiver, ci, n, call, range, how),
            MemberOf::EntityComponent(ci) => remote_of(receiver, ci, range),
            MemberOf::TraitWith(hidden, t) => Expr {
                kind: ExprKind::Local(hidden),
                ty: Ty::Thing(t),
                range,
            },
            MemberOf::HeldItem(ci) => self.held_item_expr(ci, range),
            MemberOf::Amount => self.amount_op(receiver, n, call, range, how),
            MemberOf::EnumName => enum_name_of(receiver, range),
            MemberOf::Query => self.query(n, call.unwrap_or(&[]), range),
            MemberOf::DataAll => self.data_all(n, call.unwrap_or(&[]), range),
            MemberOf::DataRevision => self.data_revision(n, call.unwrap_or(&[]), range),
            MemberOf::ListAdd => self.list_add(receiver, call.unwrap_or(&[]), range),
            MemberOf::ListEdit(edit) => self.list_edit(receiver, edit, call.unwrap_or(&[]), range),
            // One call site for both (call K: each arm's call grows this frame).
            m @ (MemberOf::AddComponent | MemberOf::Str(..) | MemberOf::BlockOf) => {
                self.rung13_member(m, n, receiver, call, range)
            }
            // Each in a function of its own (call K).
            MemberOf::TraitFn(t, mi) => self.trait_call(receiver, t, mi, n.range, call, range, how),
            MemberOf::TraitNames => Expr {
                kind: ExprKind::TraitNames(receiver),
                ty: Ty::list(Ty::Str),
                range,
            },
            MemberOf::ThingEntity => thing_entity(receiver, range),
            MemberOf::ThingBlock => Expr {
                kind: ExprKind::ThingBlock(receiver),
                ty: Ty::opt(Ty::FoundBlock),
                range,
            },
            MemberOf::BlockAs(key) => Expr {
                kind: ExprKind::BlockAs {
                    value: receiver,
                    key,
                },
                ty: Ty::opt(Ty::FoundBlock),
                range,
            },
            MemberOf::BlockCentre => match self.cx.prelude.host_ty("Vec3") {
                Some(ty) => Expr {
                    kind: ExprKind::BlockCentre(receiver),
                    ty,
                    range,
                },
                None => error_expr(range),
            },
            MemberOf::BlockCell => match self.cx.prelude.host_ty("BlockPos") {
                Some(ty) => Expr {
                    kind: ExprKind::BlockCell(receiver),
                    ty,
                    range,
                },
                None => error_expr(range),
            },
            MemberOf::OfThingEntity(member) => {
                self.of_thing_entity(receiver, member, n, call, range)
            }
            MemberOf::Count => count_of(receiver, range),
            MemberOf::Map => self.map_member(receiver, n, call, range),
            MemberOf::ListFn(kind) => self.list_fn(receiver, kind, n, call, range),
            MemberOf::WorldComponent(ci) => self.world_component(receiver, ci, range),
            MemberOf::Nearby => self.nearby(receiver, n, call.unwrap_or(&[]), range),
            // `world.count(@kind, in: area)`: the host's, a type of block in an
            // area; any other count is of things [TIER-2 A1].
            MemberOf::WorldCount
                if call.is_some_and(|args| {
                    args.iter()
                        .any(|a| a.label().is_some_and(|l| l.text == "in"))
                }) && let Some(member) = self.host_member_of(receiver.ty, &n.text) =>
            {
                self.host_member(receiver, member, n, call, range, how)
            }
            MemberOf::WorldCount => self.world_count(n, call, range),
            MemberOf::Unknown => {
                self.args_alone(call);
                error_expr(range)
            }
            MemberOf::Refused => error_expr(range),
        }
    }

    /// A host member read or called on `receiver`. Out of line, as every arm of
    /// [`Self::member`] that holds values of its own (call K).
    #[inline(never)]
    fn host_member(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let Some(args) = call.filter(|_| member.kind == MemberKind::Fn) else {
            return self.host_value(receiver, member, n, call, range);
        };
        // The host calls checked as forms of their own go through one call site, out
        // of line: each `return` here holds a value in this frame, a level of every
        // nested host call (call K; batch K).
        if is_host_form(&member) {
            return self.host_form(receiver, member, n, args, range, how);
        }
        // A level of every nested call of a host function: across its arguments it
        // holds one box and their list; before and after them is out of line.
        let Some(mut f) = self.host_fn_head(member, args) else {
            return error_expr(range);
        };
        let label = self.label_words(&mut f, args);
        let mut checked = self.args_with(&f.member.name, &f.params, &f.defaults, args, range);
        if label {
            label_key(&mut checked);
        }
        self.host_fn_end(receiver, f, checked, n, range, how)
    }

    /// A host call checked as a form of its own ([`is_host_form`]).
    #[inline(never)]
    fn host_form(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        match member.target.as_deref() {
            // `requests.send(AuctionHouse.buy, …)`: its values are the request's
            // [A7, P6; items-screens-1].
            Some(REQUEST_SEND) => self.request_send(receiver, member, n, args, range, how),
            // `Loot.roll(@game:bloom_pick)`: a list of the stacks rolled, given the
            // call's place [B7; blocks-1b].
            Some(LOOT_ROLL) => self.loot_roll(receiver, member, n, args, range, how),
            // `analytics.emit("wave.end", wave: 3)`: each labelled value a field
            // [TIER-2 A4].
            Some(ANALYTICS_EMIT) => self.analytics_emit(receiver, member, n, args, range, how),
            // `world.spawn(glitch, at: p, with: Bug(speed: 2.0))`: the thing's first
            // values [TIER-2 D6; reach].
            Some(SPAWN) => self.spawn_form(receiver, member, n, args, range, how),
            // `world.fill(…)` takes ticks: only waited [B6; world-fill]. Waited, it is
            // a host call as any other.
            Some(t) if is_world_edit(t) => {
                if self.fill_at.take() != Some(range) {
                    return self.fill_not_waited(&member.name, args, range);
                }
                let Some(f) = self.host_fn_head(member, args) else {
                    return error_expr(range);
                };
                let checked = self.args_with(&f.member.name, &f.params, &f.defaults, args, range);
                self.host_fn_end(receiver, f, checked, n, range, how)
            }
            // `player.open_screen(@game:auction, on: house)`: what the screen is about
            // [C5; items-screens-1].
            _ => self.screen_open(receiver, member, n, args, range, how),
        }
    }

    /// Whether a fill's or a replace's `undo:` is `true`, written so at the call: it
    /// says what the wait gives, so a value worked out at run time is P0889 [TIER-2
    /// A6]. The last argument, as the prelude has it.
    #[inline(never)]
    fn undoes(&mut self, call: &Expr) -> bool {
        let ExprKind::HostCall { binding, args, .. } = &call.kind else {
            return false;
        };
        let undo_last = self
            .cx
            .prelude
            .binding(*binding)
            .is_some_and(|m| m.target.as_deref() != Some(EDIT_REVERT));
        let Some(undo) = args.last().filter(|_| undo_last) else {
            return false;
        };
        match undo.kind {
            ExprKind::Bool(b) => b,
            _ if undo.ty.is_error() => false,
            _ => {
                let at = undo.range;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0889",
                        at,
                        "`undo:` says what the edit gives, so it is written `true` or `false` at the call",
                    )
                    .help("write `undo: true` to get the `Edit` back, to revert it")
                }));
                false
            }
        }
    }

    /// `world.fill(…)` called without `wait` (P0824), its arguments checked alone. Out
    /// of line: [`Self::host_member`] is a level of every nested host call, and the
    /// diagnostic held there took nested calls on a value past the 1 MiB stack
    /// (call K; batch K).
    #[inline(never)]
    fn fill_not_waited(&mut self, name: &str, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let name = name.to_string();
        self.report(diag(|| {
            Diagnostic::error(
                "P0824",
                range,
                format!("`{name}` edits the world over ticks: it is waited for, and gives how many cells changed"),
            )
            .help(format!("write `wait {name}(…) ?? 0`, as `wait world.fill(area, with: @base:stone) ?? 0`"))
        }));
        self.args_alone(Some(args));
        error_expr(range)
    }

    /// Words client code draws in the world, where the engine's label takes only
    /// words (screens-text-1 ask E6): written at the call, they are checked as a
    /// string, drawn in the mod's own language; a text value from elsewhere is
    /// drawn as its key ([`label_key`]) [C11; screens-text-1]. Whether `f` is that
    /// call. Out of line (call K).
    #[inline(never)]
    fn label_words(&mut self, f: &mut HostFn, args: &[ast::Arg<'_>]) -> bool {
        let label = self.cx.prelude.text_per_reader
            && f.member.target.as_deref() == Some("guest:draw.text");
        if label
            && args.first().and_then(|a| a.value()).is_some_and(|v| {
                matches!(v.kind(), AK::Text(_))
                    || matches!(v.kind(), AK::Literal(t) if t.kind == SyntaxKind::Str)
            })
            && let Some(p) = f.params.first_mut()
        {
            p.1 = Ty::Str;
        }
        label
    }

    /// A host function called with `args`: the function (a brain's memory typed by
    /// its kind [H6]), its parameters and their defaults. `None` when it is a mistake
    /// (reported; its arguments checked alone).
    #[inline(never)]
    fn host_fn_head(
        &mut self,
        member: Box<crate::prelude::HostMember>,
        args: &[ast::Arg<'_>],
    ) -> Option<Box<HostFn>> {
        self.host_precheck(&member, args);
        let Some(member) = self.memory_member(member, args) else {
            self.args_alone(Some(args));
            return None;
        };
        let Some(member) = self.block_as_member(member, args) else {
            self.args_alone(Some(args));
            return None;
        };
        let (params, defaults) = host_params(&member);
        Some(Box::new(HostFn {
            member,
            params,
            defaults,
        }))
    }

    /// The call of a host function, its arguments checked.
    #[inline(never)]
    fn host_fn_end(
        &mut self,
        receiver: Box<Expr>,
        f: Box<HostFn>,
        checked: Vec<Expr>,
        n: &SyntaxToken,
        range: TextRange,
        how: How,
    ) -> Expr {
        let member = f.member;
        // A team's members change only in a team kind's code [M6; client-team]: here,
        // after the arguments, not in `host_member`, whose frame is a level of every
        // nested host call (batch K's review_depth; batch L).
        if matches!(
            member.target.as_deref(),
            Some("Team.join" | "Team.leave" | "Team.disband")
        ) {
            self.team_change(&member.name, n.range);
        }
        let fails = member.fails.is_some();
        let e = self.host_call_of(receiver, member, checked, n.range, range);
        // A host function that can fail is handled as a mod's is [A1].
        if fails && !how.handled {
            self.unhandled(&e, &n.text);
        }
        e
    }

    /// Where a thing is, read on the thing: `thing.position`. A thing that is a
    /// block is at its cell's centre; any other at its entity's position. As
    /// `thing.block?.position ?? thing.entity.position`, so a mod that asks has wide
    /// things, which tell a cell from an entity [X3, X5]. The thing is read twice,
    /// as a thing is a value read from a local or a list.
    #[inline(never)]
    fn of_thing_entity(
        &mut self,
        thing: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let on_entity = self.host_value(
            Box::new(thing_entity(thing.clone(), range)),
            member,
            n,
            call,
            range,
        );
        let vec3 = self.cx.prelude.host_ty("Vec3");
        if call.is_some() || vec3 != Some(on_entity.ty) {
            return on_entity;
        }
        let ty = on_entity.ty;
        self.scopes.push(Vec::new());
        let found = self.declare("?", Ty::FoundBlock, false, thing.range, None);
        self.scopes.pop();
        let centre = Expr {
            kind: ExprKind::BlockCentre(Box::new(Expr {
                kind: ExprKind::Local(found),
                ty: Ty::FoundBlock,
                range,
            })),
            ty,
            range,
        };
        let block = Expr {
            kind: ExprKind::ThingBlock(thing),
            ty: Ty::opt(Ty::FoundBlock),
            range,
        };
        Expr {
            kind: ExprKind::OptOr {
                value: Box::new(chain_of(block, found, centre, range)),
                default: Box::new(on_entity),
            },
            ty,
            range,
        }
    }

    /// Function `mi` of trait `t`, called on a thing that offers it [X3]; `at`
    /// names it.
    #[allow(clippy::too_many_arguments)]
    fn trait_call(
        &mut self,
        thing: Box<Expr>,
        t: u16,
        mi: usize,
        at: TextRange,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let tr = &self.cx.prelude.traits[t as usize];
        let f = tr.fns[mi].clone();
        let name = format!("{}.{}", tr.name, f.name);
        // One its mod marks `deprecated("…")`: it works, and goes in the mod's next
        // major version [X6].
        self.deprecated_member(&tr.name.clone(), &f.name, at);
        let args = self.args(&f.name, &f.params, call.unwrap_or(&[]), range);
        // On a thing, a failure crosses as its error's value (crossmod-1), and is
        // handled as a mod's own call's is (P0703).
        let fails = f.fails.filter(|_| matches!(thing.ty, Ty::Thing(_)));
        let e = Expr {
            kind: ExprKind::TraitCall {
                thing,
                trait_id: t,
                method: mi,
                name,
                args,
                fails,
            },
            ty: f.ret,
            range,
        };
        if fails.is_some() && !how.handled {
            self.unhandled(&e, &f.name);
        }
        e
    }

    /// `world.all(What)`, `world.all(What, within: distance, of: place)`: what is
    /// looked for is a trait (things of any mod that offer it) or a component of
    /// the mod, and is a type, never a value.
    /// `data.all(Chapter)`: every entry of the kind whose files are `Chapter`s, as
    /// a list, in key order [Q2; rung 13].
    fn data_all(&mut self, n: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let Some(k) = self.data_kind(n, args, "all") else {
            return error_expr(range);
        };
        let prelude = self.cx.prelude;
        let root = prelude.structs[prelude.data_kinds[k].root as usize].ty;
        Expr {
            kind: ExprKind::DataAll { kind: k as u16 },
            ty: Ty::list(root),
            range,
        }
    }

    /// `data.revision(Chapter)`: an `int` that changes whenever the kind's entries
    /// or schema do, 0 for a kind the engine doesn't load [rung 13, spec 1.14].
    fn data_revision(&mut self, n: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let Some(k) = self.data_kind(n, args, "revision") else {
            return error_expr(range);
        };
        Expr {
            kind: ExprKind::DataRevision { kind: k as u16 },
            ty: Ty::Int,
            range,
        }
    }

    /// The kind of data `data.<what>(Chapter)` names, by its index in the prelude.
    #[inline(never)]
    fn data_kind(&mut self, n: &SyntaxToken, args: &[ast::Arg<'_>], what: &str) -> Option<usize> {
        let named = match args {
            [a] if a.label().is_none() => match a.value().map(|v| v.kind()) {
                Some(AK::Name(t)) => Some(t),
                _ => None,
            },
            _ => None,
        };
        let Some(t) = named else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0912",
                    n.range,
                    format!("`data.{what}` takes the struct a kind of data's files are"),
                )
                .help(format!(
                    "as in `data.{what}(Chapter)`, for `pub data Chapter in \"quests/\"`"
                ))
            }));
            return None;
        };
        let prelude = self.cx.prelude;
        let Some(k) = prelude
            .data_kinds
            .iter()
            .position(|k| prelude.structs[k.root as usize].name == t.text)
        else {
            let name = t.text.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0912",
                    t.range,
                    format!("`{name}` is no kind of data this mod declares"),
                )
                .help(format!("declare it: `pub data {name} in \"<folder>/\"`"))
            }));
            return None;
        };
        Some(k)
    }

    /// [`MemberOf::AddComponent`] and [`MemberOf::Str`], out of [`Self::member`]'s
    /// frame.
    #[inline(never)]
    fn rung13_member(
        &mut self,
        m: MemberOf,
        n: &SyntaxToken,
        receiver: Box<Expr>,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        match m {
            MemberOf::Str(op) => self.str_op(op, n, receiver, call, range),
            // A property of a block read as a type [B6; blocks-1].
            MemberOf::BlockOf => self.block_of(receiver, n, call, range),
            _ => self.add_component(receiver, call.unwrap_or(&[]), range),
        }
    }

    /// What a `string` is asked: `key.starts_with(prefix)` and `key.after(prefix)`
    /// (decided after stage 6, 2026-11-16), and the rest of C02's: `length`,
    /// `trimmed`, `lowercased`, `uppercased` read as values; `ends_with`, `before`,
    /// `contains`, `first(n)`, `last(n)`, `split(by:)` called. `op` is `None` for a
    /// name a string doesn't have. Text has none of them: it is for players.
    #[inline(never)]
    fn str_op(
        &mut self,
        op: Option<StrOp>,
        n: &SyntaxToken,
        receiver: Box<Expr>,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let Some(op) = op else {
            self.no_str_member(n);
            self.args_alone(call);
            return error_expr(range);
        };
        let name = op.name();
        if receiver.ty == Ty::Text {
            let at = n.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0224",
                    at,
                    format!("`{name}` is a string's, and this is text: text is for players and isn't taken apart"),
                )
                .help(format!("write it as a string, `let key: string = \"{{quest}}/{{task}}\"`, and ask that: `key.{name}`"))
            }));
            self.args_alone(call);
            return error_expr(range);
        }
        if op.is_property() {
            if let Some(args) = call {
                let at = n.range;
                self.report(diag(|| {
                    Diagnostic::error("P0224", at, format!("`{name}` is read, not called"))
                        .help(format!("write `key.{name}`, without `()`"))
                }));
                self.args_alone(Some(args));
            }
            let ty = if op == StrOp::Length {
                Ty::Int
            } else {
                Ty::Str
            };
            return Expr {
                kind: ExprKind::StrOp {
                    op,
                    s: receiver,
                    arg: None,
                },
                ty,
                range,
            };
        }
        let example = match op {
            StrOp::Split => "key.split(by: \"/\")".to_string(),
            StrOp::First | StrOp::Last => format!("name.{name}(3)"),
            _ => format!("key.{name}(\"{{quest}}/\")"),
        };
        let Some(args) = call else {
            let at = n.range;
            self.report(diag(|| {
                Diagnostic::error("P0224", at, format!("`{name}` is called: `{example}`"))
            }));
            return error_expr(range);
        };
        // One argument: bare, but `by:` for `split`.
        let label = (op == StrOp::Split).then_some("by");
        let value = match args {
            [a] if a.label().map(|l| l.text.as_str()) == label => a.value(),
            _ => None,
        };
        let Some(v) = value else {
            self.report(diag(|| {
                let what = match op {
                    StrOp::Split => "what it splits by",
                    StrOp::First | StrOp::Last => "how many characters",
                    _ => "the string it looks for",
                };
                Diagnostic::error(
                    "P0222",
                    range,
                    format!("`{name}` takes {what}: `{example}`"),
                )
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        };
        let (want, what) = match op {
            StrOp::StartsWith | StrOp::After => (Ty::Str, "the prefix"),
            StrOp::EndsWith | StrOp::Before => (Ty::Str, "the suffix"),
            StrOp::Split => (Ty::Str, "what `split` splits by"),
            StrOp::First | StrOp::Last => (Ty::Int, "how many characters"),
            _ => (Ty::Str, "what `contains` looks for"),
        };
        let arg = self.expr(v, Some(want));
        self.expect(&arg, want, what);
        let ty = match op {
            StrOp::After | StrOp::Before => Ty::opt(Ty::Str),
            StrOp::First | StrOp::Last => Ty::Str,
            StrOp::Split => Ty::list(Ty::Str),
            _ => Ty::Bool,
        };
        Expr {
            kind: ExprKind::StrOp {
                op,
                s: receiver,
                arg: Some(Box::new(arg)),
            },
            ty,
            range,
        }
    }

    /// A name a string doesn't have: the one meant when it is another language's
    /// (`trim`, `len`, `to_lower`) or close to one, else what a string has [C02].
    #[cold]
    #[inline(never)]
    fn no_str_member(&mut self, n: &SyntaxToken) {
        let word = n.text.as_str();
        let meant = match word {
            "trim" | "strip" => Some("trimmed"),
            "len" | "count" | "size" => Some("length"),
            "lower" | "lowercase" | "to_lower" | "to_lowercase" | "downcase" => Some("lowercased"),
            "upper" | "uppercase" | "to_upper" | "to_uppercase" | "upcase" => Some("uppercased"),
            "has_suffix" | "endswith" => Some("ends_with"),
            "has_prefix" | "startswith" => Some("starts_with"),
            "includes" | "has" => Some("contains"),
            "prefix" | "take" => Some("first"),
            "suffix" | "take_last" => Some("last"),
            _ => closest(word, StrOp::ALL.iter().map(|o| o.name())),
        };
        let by_place = matches!(
            word,
            "index" | "at" | "char_at" | "chars" | "substring" | "substr" | "slice" | "sub"
        );
        let range = n.range;
        let all = StrOp::ALL
            .iter()
            .map(|o| format!("`{}`", o.name()))
            .collect::<Vec<_>>()
            .join(", ");
        self.report(diag(|| {
            let d = Diagnostic::error("P0224", range, format!("a string has no `{word}`"));
            match meant {
                Some(m) if !by_place => d
                    .help(format!("did you mean `{m}`?"))
                    .fix(format!("change it to `{m}`"), range, m.to_string()),
                _ if by_place => d.help(
                    "a string's character at a place is `name[i]`, from 0 (a `string?`, `none` outside it); it isn't sliced by place: `first(n)` and `last(n)` take characters from either end",
                ),
                _ => d.help(format!("a string has {all}")),
            }
        }));
    }

    /// `print(…)`: one line of text in the script log, with its file and line, at
    /// the level asked (debugging decisions, 2026-11-09).
    #[inline(never)]
    fn print_call(
        &mut self,
        level: u8,
        t: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let value = match args {
            [a] if a.label().is_none() => a.value(),
            _ => None,
        };
        let Some(v) = value else {
            let name = if level == 0 { "print" } else { t.text.as_str() };
            let msg = format!("`{name}` takes one text to write: `print(\"{{count}} left\")`");
            self.report(diag(|| Diagnostic::error("P0221", range, msg)));
            self.args_alone(Some(args));
            return error_expr(range);
        };
        // Where text is a message for each reader, words written for the log are
        // a string, never collected for translation; a text value shows its key
        // [C11; screens-text-1].
        let wanted = if self.cx.prelude.text_per_reader {
            Ty::Str
        } else {
            Ty::Text
        };
        let text = self.expr(v, Some(wanted));
        if !matches!(text.ty, Ty::Text | Ty::Str) && !text.ty.is_error() {
            self.expect(&text, Ty::Text, "what `print` writes");
        }
        Expr {
            kind: ExprKind::Print {
                level,
                text: Box::new(text),
            },
            ty: Ty::Unit,
            range,
        }
    }

    /// `team.add(QuestProgress)`: the mod's own component added to an entity, a
    /// player's body or a placed thing's entity, with its starting values, when it
    /// has none. Only a component's own mod adds it (C3), and one with settings
    /// is placed by data [rung 13].
    #[inline(never)]
    fn add_component(
        &mut self,
        receiver: Box<Expr>,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let named = match args {
            [a] if a.label().is_none() => match a.value().map(|v| v.kind()) {
                Some(AK::Name(t)) => Some(t.clone()),
                _ => None,
            },
            _ => None,
        };
        let say = |me: &mut Self, at: TextRange, msg: String, help: Option<&str>| {
            me.report(diag(|| {
                let d = Diagnostic::error("P0220", at, msg);
                match help {
                    Some(h) => d.help(h),
                    None => d,
                }
            }));
            error_expr(range)
        };
        let Some(t) = named else {
            return say(
                self,
                range,
                "`add` takes one of this mod's components, by its name".into(),
                Some("as in `team.add(QuestProgress)`"),
            );
        };
        let prelude = self.cx.prelude;
        let found = self.component_named(&t.text);
        let ci = match found {
            Some(ci)
                if !prelude.is_foreign(&t.text) && self.cx.components[ci].foreign.is_none() =>
            {
                ci
            }
            _ if prelude.component_keys.contains_key(&t.text) => {
                // Its key's namespace is its mod's.
                let owner = prelude.component_keys[&t.text]
                    .split_once(':')
                    .map_or("another mod", |(m, _)| m)
                    .to_string();
                return say(
                    self,
                    t.range,
                    format!(
                        "only `{}`'s own mod adds it, and `{}` is {owner}'s",
                        t.text, t.text
                    ),
                    Some("call a function of its mod that adds it"),
                );
            }
            _ => {
                return say(
                    self,
                    t.range,
                    format!("there is no component `{}` in this mod", t.text),
                    None,
                );
            }
        };
        if !self.cx.components[ci].settings.is_empty() {
            return say(
                self,
                t.range,
                format!(
                    "`{}` has settings, which are set where it is placed: `add` takes a component without settings in this compiler",
                    t.text
                ),
                None,
            );
        }
        let entity = body_of(*receiver, Ty::Entity);
        Expr {
            kind: ExprKind::AddComponent {
                entity: Box::new(entity),
                component: ci as u16,
            },
            ty: Ty::Unit,
            range,
        }
    }

    /// `out.add(q)`: `q` added to the end of the list in `var` local `out`.
    #[inline(never)]
    fn list_add(&mut self, list: Box<Expr>, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let Ty::List(item_ty) = list.ty else {
            return error_expr(range);
        };
        let local = match list.kind {
            ExprKind::Local(id) if self.locals[id.0 as usize].mutable => Some(id),
            _ => None,
        };
        let value = match args {
            [a] if a.label().is_none() => a.value(),
            _ => None,
        };
        // A component var's list: one item more, written back [lang-core-2].
        if let (ExprKind::Var(i), Some(value)) = (&list.kind, value) {
            let item = self.expr(value, Some(*item_ty));
            self.expect(&item, *item_ty, "the item");
            return Expr {
                kind: ExprKind::ListEdit {
                    edit: ListEdit::Push,
                    place: Place::Var(*i),
                    index: None,
                    value: Some(Box::new(item)),
                },
                ty: Ty::Unit,
                range,
            };
        }
        let (Some(local), Some(value)) = (local, value) else {
            for a in args {
                if let Some(v) = a.value() {
                    self.expr(v, None);
                }
            }
            self.report(diag(|| {
                Diagnostic::error(
                    "P0206",
                    range,
                    "`add` puts one item at the end of a list the run keeps in a `var`",
                )
                .help("as in `var out: [Quest] = []` then `out.add(quest)`")
            }));
            return error_expr(range);
        };
        let item = self.expr(value, Some(*item_ty));
        self.expect(&item, *item_ty, "the item");
        Expr {
            kind: ExprKind::ListAdd {
                local,
                item: Box::new(item),
            },
            ty: Ty::Unit,
            range,
        }
    }

    fn query(&mut self, n: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let what = match args.first().and_then(|a| a.value()) {
            Some(first) => self.query_of(first),
            None => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0912",
                        n.range,
                        "`world.all` needs what to find: a component or a trait",
                    )
                    .help("as in `world.all(Freezable)`")
                }));
                None
            }
        };
        let place = self.cx.prelude.host_ty("Vec3").unwrap_or(Ty::Error);
        let (mut within, mut of) = (None, None);
        for arg in args.iter().skip(1) {
            let Some(value) = arg.value() else { continue };
            match arg.label().map(|l| l.text.as_str()) {
                Some("within") if within.is_none() => {
                    let e = self.expr(value, Some(Ty::Distance));
                    self.expect(&e, Ty::Distance, "`within`");
                    within = Some(e);
                }
                Some("of") if of.is_none() => {
                    let e = self.expr(value, Some(place));
                    self.expect(&e, place, "`of`");
                    of = Some(e);
                }
                _ => {
                    self.expr(value, None);
                    let at = arg.label().map_or(value.range(), |l| l.range);
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0913",
                            at,
                            "`world.all` takes what to find, then `within:` and `of:`",
                        )
                        .help("as in `world.all(Freezable, within: 6m, of: entity.position)`")
                    }));
                }
            }
        }
        let region = match (within, of) {
            (Some(w), Some(o)) => Some((Box::new(w), Box::new(o))),
            (None, None) => None,
            (w, _) => {
                let message = if w.is_some() {
                    "`within:` needs `of:`, the place to measure from."
                } else {
                    "`of:` needs `within:`, how far to look."
                };
                self.report(diag(|| Diagnostic::error("P0913", n.range, message)));
                None
            }
        };
        let Some(of) = what else {
            return error_expr(range);
        };
        let item = match of {
            QueryOf::Trait(t) => Ty::Thing(t),
            QueryOf::Component(_) => Ty::Entity,
        };
        Expr {
            kind: ExprKind::Query { of, region },
            ty: Ty::list(item),
            range,
        }
    }

    /// What a query looks for, from the type written first in it. A mod named
    /// before the type (`beltworks.Conveyor`) is one this mod depends on, or the
    /// one error is at the mod's name [X1].
    fn query_of(&mut self, first: ast::Expr<'_>) -> Option<QueryOf> {
        let neither = |name: &str| {
            Diagnostic::error(
                "P0912",
                first.range(),
                format!(
                    "`world.all` finds things by a component or a trait, and `{name}` is neither."
                ),
            )
        };
        let name = match first.kind() {
            AK::Name(t) => t,
            AK::Field {
                base: Some(base),
                name: Some(name),
            } => {
                let AK::Name(q) = base.kind() else {
                    let text = node_text(first);
                    self.report(diag(|| neither(&text)));
                    return None;
                };
                let prelude = self.cx.prelude;
                // `base_logic.Zone`: the mod's id, its `-`s written `_` [the owner's
                // decision, 2026-12-04].
                let id = match prelude.mod_named(q) {
                    Ok(id) => id,
                    Err(d) => {
                        self.report(d);
                        return None;
                    }
                };
                // A dependency's component, as the mod holds it [X1].
                let held = prelude.component_name("", Some(id), &name.text);
                if let Some(c) = self
                    .cx
                    .components
                    .iter()
                    .position(|c| c.is_attached() && c.name == held)
                {
                    return Some(QueryOf::Component(c as u16));
                }
                let tname = prelude.type_of_mod(id, &name.text);
                if let Some(t) = prelude
                    .traits
                    .iter()
                    .position(|x| x.name == tname)
                    .filter(|_| prelude.mod_of(tname) == id)
                {
                    return Some(QueryOf::Trait(t as u16));
                }
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0912",
                        name.range,
                        format!("`{}` has no component or trait `{}`", q.text, name.text),
                    )
                }));
                return None;
            }
            _ => {
                let text = node_text(first);
                self.report(diag(|| neither(&text)));
                return None;
            }
        };
        let trait_name = self
            .cx
            .prelude
            .type_name_in(&self.component.file, &name.text);
        if let Some(t) = self
            .cx
            .prelude
            .traits
            .iter()
            .position(|x| x.name == trait_name)
        {
            return Some(QueryOf::Trait(t as u16));
        }
        // The mod's own component, or a dependency's `pub` one: the engine finds what
        // carries it by its part, whichever mod placed it [ladder-on-base C3].
        if let Some(c) = self.component_named(&name.text) {
            return Some(QueryOf::Component(c as u16));
        }
        let prelude = self.cx.prelude;
        if let Some(d) = self.component_clash(&name.text, name.range) {
            self.report(Box::new(d));
            return None;
        }
        self.report(diag(|| {
            if prelude.ty(&name.text).is_some() || self.lookup(&name.text).is_some() {
                neither(&name.text)
            } else if prelude.clash(&name.text).is_some() {
                crate::items::no_type(prelude, name)
            } else {
                Diagnostic::error(
                    "P0912",
                    name.range,
                    format!("there is no component or trait `{}`", name.text),
                )
            }
        }));
        None
    }

    /// `world.count(What)`: how many things carry a component or offer a trait [T1].
    /// In a function of its own: `member` is a level of every nested call, and
    /// holds only what it needs across one (call K).
    fn world_count(
        &mut self,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let args = call.unwrap_or(&[]);
        let what = match args.first().and_then(|a| a.value()) {
            Some(first) if args.len() == 1 => self.query_of(first),
            _ => {
                self.args_alone(call);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0912",
                        n.range,
                        "`world.count` takes what to count: a component or a trait",
                    )
                    .help("as in `world.count(Enemy)`")
                }));
                None
            }
        };
        match what {
            Some(of) => {
                let item = match of {
                    QueryOf::Trait(t) => Ty::Thing(t),
                    QueryOf::Component(_) => Ty::Entity,
                };
                count_of(
                    Box::new(Expr {
                        kind: ExprKind::Query { of, region: None },
                        ty: Ty::list(item),
                        range,
                    }),
                    range,
                )
            }
            None => error_expr(range),
        }
    }

    /// What a list has by the name `n` [T3]. In a function of its own, for the same
    /// reason as [`Self::world_count`].
    fn list_member(&mut self, n: &SyntaxToken, called: bool) -> MemberOf {
        let kind = match n.text.as_str() {
            "count" if !called => return MemberOf::Count,
            // How many pass a test [A5].
            "count" => Some((ListFn::CountIf, true)),
            "first" => Some((ListFn::First, false)),
            "last" => Some((ListFn::Last, false)),
            "max_by" => Some((ListFn::MaxBy, true)),
            "min_by" => Some((ListFn::MinBy, true)),
            "any" => Some((ListFn::Any, true)),
            "filter" => Some((ListFn::Filter, true)),
            "contains" => Some((ListFn::Contains, true)),
            "sort_by" => Some((ListFn::SortBy, true)),
            "map" => Some((ListFn::Map, true)),
            "add" if called => return MemberOf::ListAdd,
            "insert" if called => return MemberOf::ListEdit(ListEdit::Insert),
            "remove" if called => return MemberOf::ListEdit(ListEdit::RemoveAt),
            _ => None,
        };
        match kind {
            Some((kind, takes)) if takes == called => return MemberOf::ListFn(kind),
            Some((kind, true)) => {
                let help = if kind == ListFn::Contains {
                    "it takes the value to look for: `liked.contains(drop.kind)`".to_string()
                } else {
                    format!(
                        "it takes a closure: `foes.{}(foe => foe.Health.current)`",
                        n.text
                    )
                };
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0212",
                        n.range,
                        format!("`{}` is a function: call it with `( )`", n.text),
                    )
                    .help(help)
                }));
            }
            Some((_, false)) => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0211",
                        n.range,
                        format!(
                            "`{}` is a value, not a function: leave out the `( )`",
                            n.text
                        ),
                    )
                }));
            }
            None => {
                self.report(diag(|| {
                    Diagnostic::error(
                        if called { "P0206" } else { "P0205" },
                        n.range,
                        format!("a list has no `{}` in this compiler", n.text),
                    )
                    .help(
                        "a list has `count` (and `count` of a test), `first`, `last`, `max_by`, `min_by`, `any`, `filter` and `contains`, and can be looped over with `for`",
                    )
                }));
            }
        }
        // What was handed to something a list has not is not looked at: a
        // closure there is no mistake of its own.
        MemberOf::Refused
    }

    /// `max(a, b)`, `min(a, b)`: two numbers of one type, and one of them back.
    fn min_max(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let values: Vec<ast::Expr<'_>> = args.iter().filter_map(|a| a.value()).collect();
        // Two or more, given bare [C12]: `min(a, b, c)` is `min(min(a, b), c)`.
        let [first, rest @ ..] = values.as_slice() else {
            return self.min_max_few(t, args, range);
        };
        if rest.is_empty() {
            return self.min_max_few(t, args, range);
        }
        let mut acc = self.expr(*first, None);
        for b in rest {
            let mut y = self.expr(*b, Some(acc.ty));
            let mut x = acc;
            // A whole number beside a float or a quantity: a bare `0` takes the
            // other's unit, as it does beside `+`.
            if x.ty.is_floating() && y.ty == Ty::Int {
                self.coerce_zero(&mut y, x.ty);
            } else if y.ty.is_floating() && x.ty == Ty::Int {
                self.coerce_zero(&mut x, y.ty);
            }
            if x.ty.is_error() || y.ty.is_error() {
                return error_expr(range);
            }
            let numbers = x.ty == Ty::Int || x.ty.is_floating();
            if !numbers || x.ty != y.ty {
                let (ax, ay) = (self.a(x.ty), self.a(y.ty));
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0311",
                        y.range,
                        format!(
                            "`{}` takes numbers of one kind, and these are {ax} and {ay}",
                            t.text
                        ),
                    )
                }));
                return error_expr(range);
            }
            let ty = x.ty;
            acc = Expr {
                kind: ExprKind::Binary(
                    if t.text == "max" {
                        BinOp::Max
                    } else {
                        BinOp::Min
                    },
                    Box::new(x),
                    Box::new(y),
                ),
                ty,
                range,
            };
        }
        acc
    }

    /// `min` or `max` of fewer than two numbers.
    fn min_max_few(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        self.args_alone(Some(args));
        self.report(diag(|| {
            Diagnostic::error(
                "P0218",
                t.range,
                format!("`{}` takes two or more numbers: `{}(a, b)`", t.text, t.text),
            )
        }));
        error_expr(range)
    }

    /// Whether this component is a team kind's: its key is a `team_kind` the data
    /// declares (`Party` of `base:party`).
    fn own_team_kind(&self) -> bool {
        self.cx
            .prelude
            .component_keys
            .get(&self.component.name)
            .is_some_and(|key| self.cx.assets.has(key, "team_kind"))
    }

    /// Whether `base` is the bare word `realm`, the realm's [K7]. Out of line (call
    /// K): `call` is a level of every nested call.
    #[inline(never)]
    fn names_realm(&self, base: ast::Expr<'_>) -> bool {
        matches!(base.kind(), AK::Name(t) if t.text == crate::items::REALM) && self.bare_realm()
    }

    /// Whether `name` is a function of the prelude's `Realm` (`realm.open_world`),
    /// called as any host function is, not a realm component's [O8;
    /// experience-worlds].
    fn realm_member(&self, name: &str) -> bool {
        self.cx
            .prelude
            .host_ty("Realm")
            .is_some_and(|r| self.cx.prelude.member(r, name).is_some())
    }

    /// Whether `realm` is the realm's word here: no local, member or host value
    /// takes the name.
    fn bare_realm(&self) -> bool {
        let r = crate::items::REALM;
        self.lookup(r).is_none()
            && self.component.var(r).is_none()
            && self.component.setting(r).is_none()
            && self.component.need(r).is_none()
            && self.cx.prelude.global(r).is_none_or(|g| {
                // The prelude's own `realm` (`realm.open_world`) leaves the word its
                // other calls to the realm's components [O8; experience-worlds].
                Some(g.result) == self.cx.prelude.host_ty("Realm")
            })
    }

    /// `realm.report(player, …)`: the function of the realm component that declares
    /// it (the mod's, or a dependency's `pub fn`), on the carrier of the realm the
    /// call's first argument, a player, is in [K7; base-lib-4, PROVISIONAL]. The
    /// player is named by a name, so reading it for its realm and passing it read the
    /// same player once each.
    #[inline(never)]
    fn realm_call(
        &mut self,
        at: TextRange,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let by: Vec<usize> = self
            .cx
            .components
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.is_attached()
                    && c.func(&n.text)
                        .is_some_and(|(_, f)| f.public || c.foreign.is_none())
            })
            .map(|(i, _)| i)
            .collect();
        let ci = match by.as_slice() {
            [one] => *one,
            [] => {
                let name = n.text.clone();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0208",
                        n.range,
                        format!("no realm component has a function `{name}`"),
                    )
                    .help(format!(
                        "`realm.{name}(player, …)` calls `{name}` of the realm component that declares it, the mod's or a dependency's `pub fn`"
                    ))
                }));
                self.args_alone(Some(args));
                return error_expr(range);
            }
            many => {
                let names: Vec<String> = many
                    .iter()
                    .map(|i| format!("`{}`", self.cx.components[*i].name))
                    .collect();
                let name = n.text.clone();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0208",
                        n.range,
                        format!("`realm.{name}` could be {}'s", names.join(" or ")),
                    )
                    .help("call it through the player's realm: `player.realm.Happenings.report(…)`")
                }));
                self.args_alone(Some(args));
                return error_expr(range);
            }
        };
        let first = args
            .first()
            .filter(|a| a.label().is_none())
            .and_then(|a| a.value())
            .filter(|e| matches!(e.kind(), AK::Name(_)));
        let Some(first) = first else {
            let name = n.text.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0228",
                    n.range,
                    format!(
                        "`realm.{name}` is given the player whose realm it is first, by a name: `realm.{name}(player, …)`"
                    ),
                )
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        };
        let player = self.expr(first, Some(Ty::Player));
        if player.ty.is_error() {
            self.args_alone(Some(args));
            return error_expr(range);
        }
        if player.ty != Ty::Player {
            let what = self.a(player.ty);
            let name = n.text.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0228",
                    player.range,
                    format!("`realm.{name}` is given the player whose realm it is first, but this is {what}"),
                )
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        }
        let Some(realm) = self
            .cx
            .prelude
            .member(Ty::Player, crate::items::REALM)
            .cloned()
        else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0905",
                    at,
                    "a player's realm can't be reached on this host",
                )
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        };
        let missing = self.missing(&realm, at);
        let carrier = Expr {
            kind: ExprKind::HostCall {
                binding: realm.id,
                receiver: Box::new(player),
                args: Vec::new(),
                missing,
            },
            ty: Ty::Entity,
            range: at,
        };
        self.remote_call(Box::new(carrier), ci as u16, n, Some(args), range, how)
    }

    /// [`Self::member`] of a setting's placed thing's component: its function on that
    /// thing, as on another entity [K2d; base-lib-4].
    #[inline(never)]
    fn carried_call(
        &mut self,
        receiver: Box<Expr>,
        ci: u16,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let at = receiver.range;
        let entity = Box::new(Expr {
            kind: ExprKind::PlacedEntity(receiver),
            ty: Ty::Entity,
            range: at,
        });
        self.remote_call(entity, ci, n, call, range, how)
    }

    /// The component a setting's placed thing carries (`let hill: Zone`), when `n`
    /// is one of its functions or a var it lets others read [K2d; base-lib-4]. A
    /// member of the placed thing's own type (`Marker.position`) is that type's.
    #[inline(never)]
    fn carried_member(&self, receiver: &Expr, n: &SyntaxToken) -> Option<u16> {
        let ExprKind::Setting(si) = receiver.kind else {
            return None;
        };
        let s = &self.component.settings[si];
        let (name, _) = s.named.as_ref().filter(|_| s.carries)?;
        let ci = self.component_named(name)?;
        let comp = &self.cx.components[ci];
        let getter = crate::items::getter_name(&n.text);
        let has = comp.func(&n.text).is_some()
            || comp.func(&getter).is_some_and(|(_, f)| f.getter.is_some());
        (has && self.cx.prelude.member(receiver.ty, &n.text).is_none()).then_some(ci as u16)
    }

    /// `me.Wand`'s expression [items-1, R12.3]. Out of line: the member dispatch is
    /// on the stack at every level of a nested call (review_depth).
    #[inline(never)]
    fn held_item_expr(&self, ci: u16, range: TextRange) -> Expr {
        Expr {
            kind: ExprKind::HeldItem(ci),
            ty: Ty::opt(held_view(&self.cx.components[ci as usize])),
            range,
        }
    }

    /// The mod's component named `name` (its own or a dependency's): never a
    /// struct's or an `extend`'s functions, whose holders carry their type's name.
    /// `me.Item` (`receiver.Item` for item `ci`): the item's synced vars as the local
    /// player's machine shows them, which only client code reads, on `me` alone
    /// (P0883) [items-1, R12.3].
    #[inline(never)]
    fn held_member(&mut self, receiver: &Expr, ci: usize, n: &SyntaxToken) -> MemberOf {
        let on_me = matches!(&receiver.kind, ExprKind::HostCall { binding, .. }
            if self.cx.prelude.binding(*binding).and_then(|m| m.target.as_deref()) == Some("guest:me"));
        if self.component.client.is_some() && on_me {
            return MemberOf::HeldItem(ci as u16);
        }
        let name = self.cx.components[ci].name.clone();
        self.report(diag(|| {
            Diagnostic::error(
                "P0883",
                n.range,
                format!("`me.{name}` is client code's: the items the player at this machine holds"),
            )
            .help("an item's own code reads its vars; another player's items are theirs")
        }));
        MemberOf::Refused
    }

    /// P0884 when struct `s` is a held item's view (`me.Wand`) and `n` one of that
    /// item's plain vars, which never leave the server.
    #[inline(never)]
    fn held_plain_var(
        &mut self,
        s: crate::ty::Interned<crate::ty::StructTy>,
        n: &SyntaxToken,
    ) -> Option<MemberOf> {
        let item = self
            .cx
            .components
            .iter()
            .find(|c| c.is(KindClass::PerHandleWithState) && c.name == s.name)?;
        let var = item
            .vars
            .iter()
            .find(|v| v.name == n.text && v.audience == crate::items::Audience::Server)?;
        let (item_name, var_name) = (item.name.clone(), var.name.clone());
        self.report(diag(|| {
            Diagnostic::error(
                "P0884",
                n.range,
                format!(
                    "`{var_name}` is a plain `var` of `{item_name}`: it never leaves the server"
                ),
            )
            .help("make it `sync var` for the player's machine to see it")
        }));
        Some(MemberOf::Refused)
    }

    /// The `pub` trait (the mod's or a dependency's) `name` is, where it isn't a
    /// component: what a `with` may name besides components [X3; trait-remainders].
    fn with_trait(&self, name: &str) -> Option<u16> {
        if self.component_named(name).is_some() {
            return None;
        }
        let prelude = self.cx.prelude;
        prelude
            .trait_named(name)
            .filter(|_| prelude.is_foreign(name) || prelude.publics.contains(name))
    }

    /// What code reads a var of the component as: its type, or for one that keeps
    /// a component (`var hill: Zone?`) that component on the entity it keeps,
    /// carried as the entity is [M1].
    fn var_ty(&self, v: &crate::items::VarSig) -> Ty {
        match &v.held {
            None => v.ty,
            Some((name, _)) => match self.component_named(name) {
                Some(ci) => Ty::opt(Ty::Remote(ci as u16)),
                None => Ty::Error,
            },
        }
    }

    /// Whether one of the mod's type aliases names `name` among its components: a
    /// wrong one is said at the alias, not where the alias is used [F12].
    fn alias_says(&self, name: &str) -> bool {
        self.cx
            .prelude
            .aliases
            .iter()
            .any(|a| a.origin.is_none() && a.own_with.iter().any(|(w, _)| w == name))
    }

    fn component_named(&self, name: &str) -> Option<usize> {
        let held = self.held(name);
        self.cx
            .components
            .iter()
            .position(|c| c.is_attached() && c.name == held)
    }

    /// The name the mod holds a component under, as this body's file writes it:
    /// what its `import`s rename is the dependency's [X1].
    fn held(&self, written: &str) -> String {
        self.cx
            .prelude
            .component_name(&self.component.file, None, written)
    }

    /// P0609 for a component's name two dependencies share, written bare [X1].
    fn component_clash(&self, name: &str, at: TextRange) -> Option<Diagnostic> {
        let (a, b) = self.cx.prelude.component_clash(name)?;
        Some(crate::items::clash_error(name, "component", a, b, at))
    }

    /// P0210 for `name`, which no component has: what it is instead, or the
    /// closest component's name.
    fn no_component(&self, name: &str, at: TextRange) -> Diagnostic {
        if let Some(d) = self.component_clash(name, at) {
            return d;
        }
        let words = self.cx.prelude.words();
        // A per-handle kind's unit is a type of its handles: "a block type".
        let other = self
            .cx
            .components
            .iter()
            .find(|c| !c.is_attached() && c.name == name)
            .map(|c| match c.holder {
                Holder::Struct(_) => "a struct".to_string(),
                Holder::Kind(k) if k.class() == KindClass::PerHandle => {
                    let word = k.word(words.0).unwrap_or("kind");
                    format!("{} type", crate::surface::a(word))
                }
                _ => "a type".to_string(),
            });
        let holder = words.noun("holder");
        if let Some(what) = other {
            return Diagnostic::error(
                "P0210",
                at,
                format!("`{name}` is {what}, not {}", crate::surface::a(holder)),
            )
            .help(format!(
                "`with` names {}: what {} carries",
                words.noun("holders"),
                crate::surface::a(words.noun("carrier"))
            ));
        }
        // A trait the mod keeps to itself: only a `pub` trait's offers are found on
        // an entity, any mod's, since only those reach the host [X3; independent
        // audit, 2026-12-05, finding 14].
        if self.cx.prelude.traits.iter().any(|tr| tr.name == name) {
            return Diagnostic::error(
                "P0210",
                at,
                format!("`{name}` is a trait that isn't `pub`, and a `with` names only a `pub` trait"),
            )
            .help(format!(
                "write `pub trait {name}`: the thing that offers it is found on the entity, any mod's"
            ));
        }
        let known = self
            .cx
            .components
            .iter()
            .filter(|c| c.is_attached())
            .map(|c| c.name.as_str());
        let mut d = Diagnostic::error("P0210", at, format!("there is no {holder} `{name}`"));
        if let Some(c) = closest(name, known) {
            d = d.help(format!("did you mean `{c}`?"));
        }
        d
    }

    /// Whether component `of` needs `component`, itself or through what it needs:
    /// an entity with an `Enemy` has everything `Enemy` needs [T8].
    fn needs_it(&self, of: &str, component: &str, depth: usize) -> bool {
        if depth > 8 {
            return false;
        }
        self.cx
            .components
            .iter()
            .find(|c| c.is_attached() && c.name == of)
            .is_some_and(|c| {
                c.needs.iter().any(|n| {
                    n.component == component || self.needs_it(&n.component, component, depth + 1)
                })
            })
    }

    /// The mod's components an entity value is known to carry, from where it came:
    /// a query for a component, a list of what one found, a local that holds one.
    /// For a list, what each of its items carries.
    fn carried(&self, e: &Expr) -> Vec<String> {
        match &e.kind {
            ExprKind::Query {
                of: QueryOf::Component(c),
                ..
            } => vec![self.cx.components[*c as usize].name.clone()],
            ExprKind::ListFn { list, .. } => self.carried(list),
            ExprKind::Some(x) => self.carried(x),
            // What was spawned carries what its prefab says its things do.
            ExprKind::HostCall { binding, args, .. } if self.is_spawn(*binding) => args
                .first()
                .map(|p| self.prefab_carries(p))
                .unwrap_or_default(),
            ExprKind::Local(id) => {
                if let Some((_, with, _)) = self.withs.iter().find(|(x, _, _)| x == id) {
                    return with.clone();
                }
                match self.inits.get(id.0 as usize) {
                    Some(Some(init)) => self.carried(init),
                    _ => Vec::new(),
                }
            }
            ExprKind::If {
                then_value,
                else_value,
                ..
            } => {
                let a = self.carried(then_value);
                let b = self.carried(else_value);
                a.into_iter().filter(|c| b.contains(c)).collect()
            }
            ExprKind::Match { arms, .. } => {
                let mut all: Option<Vec<String>> = None;
                for arm in arms {
                    let Some(v) = &arm.value else { continue };
                    let c = self.carried(v);
                    all = Some(match all {
                        None => c,
                        Some(a) => a.into_iter().filter(|x| c.contains(x)).collect(),
                    });
                }
                all.unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    /// For a call made as a statement on an entity a local or a var holds (the spawn
    /// in this body, a parameter, a var: wherever it came from):
    /// `if foe.pending { start <the held function>(foe, …) } else { the call }`, so a
    /// call on an entity spawned in this run is made when it exists [rung 9 §2.6;
    /// patina-1.0.md 167]. The held function is one [`crate::items::held_calls`] made
    /// for this component and this callee; with none, the call is made as it stands,
    /// and fails if the entity is still to come. A local or a var is read again at no
    /// cost, so the entity is worked out once more for the call.
    fn held_call(&self, e: &Expr) -> Option<Stmt> {
        use crate::items::Held;
        // Predicted code outside `server { }` spawns nothing, so nothing it calls on
        // is still to come.
        if self.predicted && !self.in_server {
            return None;
        }
        // The entity the call is on, what of it, and the call's own values.
        let (on, held, args): (&Expr, Held, &[Expr]) = match &e.kind {
            ExprKind::RemoteCall {
                entity,
                component,
                func,
                args,
                ..
            } => {
                let c = &self.cx.components[*component as usize];
                (
                    entity,
                    Held::Component {
                        component: c.name.clone(),
                        func: c.fns[*func].name.clone(),
                    },
                    args,
                )
            }
            ExprKind::HostCall {
                binding,
                receiver,
                args,
                missing: None,
            } => {
                let func = self.cx.prelude.binding(*binding)?.name.clone();
                match &receiver.kind {
                    ExprKind::HostCall {
                        binding: part,
                        receiver: on,
                        args: none,
                        ..
                    } if none.is_empty() => (
                        on,
                        Held::Host {
                            part: Some(self.cx.prelude.binding(*part)?.name.clone()),
                            func,
                        },
                        args,
                    ),
                    _ => (receiver, Held::Host { part: None, func }, args),
                }
            }
            _ => return None,
        };
        // A component call's receiver is typed as that component on its entity
        // (`Remote`); a host call's is the entity itself.
        if !matches!(on.ty, Ty::Entity | Ty::Remote(_))
            || !matches!(on.kind, ExprKind::Local(_) | ExprKind::Var(_))
        {
            return None;
        }
        let (fi, f) = self.component.func(&held.name())?;
        // The held function leaves out a host function's last parameters that
        // default to `none` when no call it was made for gives them
        // ([`crate::items::held_calls`]): a call that gives one is made as it stands.
        let kept = f.params.len() - 1;
        if args
            .get(kept..)
            .is_some_and(|rest| rest.iter().any(|a| a.kind != ExprKind::None))
        {
            return None;
        }
        let pending = self.cx.prelude.member(Ty::Entity, "pending")?;
        let range = e.range;
        let entity = Expr {
            kind: on.kind.clone(),
            ty: Ty::Entity,
            range,
        };
        let mut handed = vec![entity.clone()];
        handed.extend(args.iter().take(kept).cloned());
        Some(Stmt::If {
            cond: Expr {
                kind: ExprKind::HostCall {
                    binding: pending.id,
                    receiver: Box::new(entity),
                    args: Vec::new(),
                    missing: None,
                },
                ty: Ty::Bool,
                range,
            },
            then: vec![Stmt::Expr(Expr {
                kind: ExprKind::Start {
                    component: self.comp_index,
                    func: fi,
                    qualified: f.qualified.clone(),
                    args: handed,
                    params: f.params.iter().map(|p| p.ty).collect(),
                },
                ty: Ty::Task,
                range,
            })],
            otherwise: vec![Stmt::Expr(e.clone())],
            range,
        })
    }

    /// Whether a host binding is `world.spawn`.
    fn is_spawn(&self, binding: patina_host::BindingId) -> bool {
        self.cx
            .prelude
            .binding(binding)
            .is_some_and(|m| m.target.as_deref() == Some("guest:spawn"))
    }

    /// What the things of a prefab carry: the `with` of the setting it came from
    /// (`let goblin: Prefab with Enemy`), through the locals and `if`s between.
    fn prefab_carries(&self, e: &Expr) -> Vec<String> {
        match &e.kind {
            ExprKind::Setting(i) => self.component.settings[*i]
                .with
                .iter()
                .map(|w| w.0.clone())
                .collect(),
            ExprKind::Local(id) => match self.inits.get(id.0 as usize) {
                Some(Some(init)) => self.prefab_carries(init),
                _ => Vec::new(),
            },
            ExprKind::If {
                then_value,
                else_value,
                ..
            } => {
                let a = self.prefab_carries(then_value);
                let b = self.prefab_carries(else_value);
                a.into_iter().filter(|c| b.contains(c)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// `world.Waves`: the component on the entity the world's own components are
    /// on, reached as any component on another entity is [M1].
    fn world_component(&mut self, world: Box<Expr>, ci: u16, range: TextRange) -> Expr {
        let Some(carrier) = self.cx.prelude.member(world.ty, "carrier").cloned() else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0909",
                    range,
                    "a world's components can't be reached on this host yet",
                )
            }));
            return error_expr(range);
        };
        let on = Expr {
            kind: ExprKind::HostCall {
                binding: carrier.id,
                receiver: world,
                args: Vec::new(),
                missing: None,
            },
            ty: Ty::Entity,
            range,
        };
        remote_of(Box::new(on), ci, range)
    }

    /// `world.spawn(kind, at: place, with: Bug(speed: 2.0))`: the spawn, and the new
    /// thing's `Bug` from its first tick, each var as `with:` gives it or as `Bug`
    /// declares it [TIER-2 D6; reach]; `with: [Bug(…), Glow(…)]` gives several
    /// [the owner's decision 7, 2026-12-04]. The call's arguments are the spawn's,
    /// then how many components, each one's index and a mask of its vars given (bit
    /// `i` for var `i`), then their values, component by component, in the vars'
    /// order. Without `with:` it is the spawn as before.
    #[inline(never)]
    fn spawn_form(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let with = args
            .iter()
            .position(|a| a.label().is_some_and(|t| t.text == "with"));
        let rest: Vec<ast::Arg<'_>> = args
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != with)
            .map(|(_, a)| *a)
            .collect();
        let Some(f) = self.host_fn_head(member, &rest) else {
            if let Some(w) = with.and_then(|i| args[i].value()) {
                self.expr(w, None);
            }
            return error_expr(range);
        };
        let mut checked = self.args_with(&f.member.name, &f.params, &f.defaults, &rest, range);
        if let Some(w) = with {
            match self.spawn_start(args[w], range) {
                Some(start) => checked.extend(start),
                None => return error_expr(range),
            }
        }
        self.host_fn_end(receiver, f, checked, n, range, how)
    }

    /// `with: Bug(speed: 2.0)`, or several components at once, `with: [Bug(speed:
    /// 2.0), Glow(level: 3)]`: how many components, each one's index and the mask of
    /// its vars given, then the given vars' values, component by component in the
    /// list's order [TIER-2 D6; the owner's decision 7, 2026-12-04]; `None` when it
    /// is a mistake (reported).
    fn spawn_start(&mut self, arg: ast::Arg<'_>, range: TextRange) -> Option<Vec<Expr>> {
        let at = arg.value().map_or(range, |v| v.range());
        let v = arg.value()?;
        let (elements, listed) = match v.kind() {
            AK::List(items) => (items, true),
            _ => (vec![v], false),
        };
        if elements.is_empty() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0332",
                    at,
                    "`with:` gives at least one component: `with: [Bug(speed: 2.0), Glow()]`",
                )
                .help("leave `with:` out for a thing with only its prefab's data")
            }));
            return None;
        }
        let mut groups: Vec<(usize, u64, Vec<Expr>)> = Vec::new();
        let mut ok = true;
        for element in elements {
            let Some((ci, mask, values)) = self.spawn_one(element, listed) else {
                ok = false;
                continue;
            };
            if groups.iter().any(|(c, ..)| *c == ci) {
                let name = self.cx.components[ci].name.clone();
                let at = element.range();
                self.report(diag(|| {
                    Diagnostic::error("P0333", at, format!("`with:` gives `{name}` twice"))
                        .help("give each component once, with all the vars it starts with")
                }));
                ok = false;
                continue;
            }
            groups.push((ci, mask, values));
        }
        if !ok {
            return None;
        }
        let int = |n: i64| Expr {
            kind: ExprKind::Int(n),
            ty: Ty::Int,
            range: at,
        };
        let mut out = vec![int(groups.len() as i64)];
        for (ci, mask, _) in &groups {
            out.push(int(*ci as i64));
            out.push(int(*mask as i64));
        }
        out.extend(groups.into_iter().flat_map(|(.., values)| values));
        Some(out)
    }

    /// One component of `with:`, `Bug(speed: 2.0)`: its index, the mask of the vars
    /// given and their values in the vars' order; `None` when it is a mistake
    /// (reported). `listed` says it is an item of `with:`'s list.
    fn spawn_one(&mut self, v: ast::Expr<'_>, listed: bool) -> Option<(usize, u64, Vec<Expr>)> {
        let at = v.range();
        let shape = |this: &mut Self| {
            this.report(diag(|| {
                let what = match listed {
                    true => "each of `with:`'s items is a component of this mod and the first values of its vars: `with: [Bug(speed: 2.0), Glow()]`",
                    false => "`with:` gives a component of this mod and the first values of its vars: `with: Bug(speed: 2.0)`",
                };
                Diagnostic::error("P0332", at, what)
                .help("a var `with:` doesn't name starts as the component declares it; its settings are the prefab's data")
            }));
        };
        let AK::Call {
            callee: Some(callee),
            args: given,
        } = v.kind()
        else {
            self.expr(v, None);
            shape(self);
            return None;
        };
        let ci = match callee.kind() {
            AK::Name(t) => self.cx.components.iter().position(|c| {
                c.name == t.text && c.is_attached() && c.foreign.is_none() && c.client.is_none()
            }),
            _ => None,
        };
        let Some(ci) = ci else {
            self.args_alone(Some(given.as_slice()));
            shape(self);
            return None;
        };
        let vars: Vec<(String, Ty)> = self.cx.components[ci]
            .vars
            .iter()
            .map(|v| (v.name.clone(), v.ty))
            .collect();
        let cname = self.cx.components[ci].name.clone();
        let mut values: Vec<(usize, Expr)> = Vec::new();
        let mut ok = true;
        for a in &given {
            let Some(value) = a.value() else { continue };
            let label = a.label();
            let found = label.and_then(|t| vars.iter().position(|(n, _)| *n == t.text));
            let Some(i) = found.filter(|i| *i < SPAWN_WITH_VARS) else {
                self.expr(value, None);
                let what = match label {
                    Some(t) => format!("`{cname}` has no var `{}`", t.text),
                    None => "each of `with:`'s values is named by its var: `Bug(speed: 2.0)`"
                        .to_string(),
                };
                let at = label.map_or(value.range(), |t| t.range);
                self.report(diag(|| {
                    Diagnostic::error("P0333", at, what)
                        .help("`with:` names vars; a setting is the prefab's data, and a function's value is set on a later tick")
                }));
                ok = false;
                continue;
            };
            if values.iter().any(|(j, _)| *j == i) {
                self.expr(value, None);
                let name = vars[i].0.clone();
                let at = label.map_or(value.range(), |t| t.range);
                self.report(diag(|| {
                    Diagnostic::error("P0333", at, format!("`with:` gives `{name}` twice"))
                }));
                ok = false;
                continue;
            }
            let want = vars[i].1;
            let e = Box::new(self.expr(value, Some(want)));
            let mut out = Vec::new();
            self.arg_fits(e, want, &cname, &vars[i].0, &mut out, value);
            match out.pop() {
                Some(e) if !e.ty.is_error() => values.push((i, e)),
                _ => ok = false,
            }
        }
        if !ok {
            return None;
        }
        values.sort_by_key(|(i, _)| *i);
        let mask = values.iter().fold(0u64, |m, (i, _)| m | (1u64 << i));
        Some((ci, mask, values.into_iter().map(|(_, e)| e).collect()))
    }

    /// `crypt.Waves?.f()` as a statement: when the world is open and its carrier
    /// has the component, the call; else nothing [O8; reach]. Anything but a world
    /// before the component is the `?.` misuse it always was.
    fn opt_world_call(
        &mut self,
        source: ast::Expr<'_>,
        component: &SyntaxToken,
        ci: u16,
        f: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Stmt {
        let world = self.expr(source, None);
        // `player.CoinPurse?.add(1)`: called when the entity carries one [C2].
        if matches!(world.ty, Ty::Entity | Ty::Player) {
            let inner = world.ty;
            return self.carried_call_stmt(world, inner, component, ci, f, args, range);
        }
        let open = self.cx.prelude.member(world.ty, "open_carrier").cloned();
        let Some(open) = open else {
            if !world.ty.is_error() {
                let through = self.member(Box::new(world), component, None, range, How::default());
                if !through.ty.is_error() {
                    let what = self.a(through.ty);
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0327",
                            f.range,
                            format!(
                                "`?.` is for a value that might be `none`, but this is always {what}"
                            ),
                        )
                        .fix(
                            "use `.`",
                            TextRange::new(f.range.start - 2, f.range.start),
                            ".",
                        )
                    }));
                }
            }
            self.args_alone(Some(args));
            return Stmt::Expr(error_expr(range));
        };
        let value = Expr {
            kind: ExprKind::HostCall {
                binding: open.id,
                receiver: Box::new(world),
                args: Vec::new(),
                missing: None,
            },
            ty: Ty::opt(Ty::Entity),
            range,
        };
        self.scopes.push(Vec::new());
        let local = self.declare("?", Ty::Entity, false, value.range, None);
        self.withs
            .push((local, vec![component.text.clone()], component.range.end));
        let receiver = remote_of(
            Box::new(Expr {
                kind: ExprKind::Local(local),
                ty: Ty::Entity,
                range: value.range,
            }),
            ci,
            range,
        );
        let how = How {
            handled: false,
            started: false,
            statement: true,
        };
        let then = self.member(Box::new(receiver), f, Some(args), range, how);
        self.scopes.pop();
        Stmt::IfLet {
            local,
            value,
            with: vec![component.text.clone()],
            then: vec![Stmt::Expr(then)],
            otherwise: Vec::new(),
            range,
        }
    }

    /// `owner?.CoinPurse?.add(bounty)` as a statement: when the value is there and
    /// carries the component, the call; else nothing [F1, C2]. It is the `if let`
    /// that says the same: `if let p: Player with CoinPurse = owner { … }`.
    fn opt_component_call(
        &mut self,
        source: ast::Expr<'_>,
        component: &SyntaxToken,
        ci: u16,
        f: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Stmt {
        let value = self.expr(source, None);
        let inner = match value.ty {
            Ty::Opt(t) if matches!(*t, Ty::Entity | Ty::Player) => *t,
            Ty::Error => Ty::Error,
            other => {
                let what = self.a(other);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0327",
                        component.range,
                        format!("`?.` is for an entity that might be `none`, but this is {what}"),
                    )
                }));
                Ty::Error
            }
        };
        self.carried_call_stmt(value, inner, component, ci, f, args, range)
    }

    /// `value`'s component `ci` called when `value` (of `inner` when it is there) is
    /// there and carries one: the `if let … with` it means, as a statement; what the
    /// call gives is not kept [C2].
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn carried_call_stmt(
        &mut self,
        value: Expr,
        inner: Ty,
        component: &SyntaxToken,
        ci: u16,
        f: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Stmt {
        self.scopes.push(Vec::new());
        let local = self.declare("?", inner, false, value.range, None);
        self.withs
            .push((local, vec![component.text.clone()], component.range.end));
        let receiver = remote_of(
            Box::new(Expr {
                kind: ExprKind::Local(local),
                ty: inner,
                range: value.range,
            }),
            ci,
            range,
        );
        let how = How {
            handled: false,
            started: false,
            statement: true,
        };
        let then = if inner.is_error() {
            self.args_alone(Some(args));
            error_expr(range)
        } else {
            self.member(Box::new(receiver), f, Some(args), range, how)
        };
        self.scopes.pop();
        Stmt::IfLet {
            local,
            value,
            with: vec![component.text.clone()],
            then: vec![Stmt::Expr(then)],
            otherwise: Vec::new(),
            range,
        }
    }

    /// Why a value that might be none might be: "there may be no enemy in range."
    /// for the first, last, greatest or least of what a query found, wherever the
    /// value went since. None when the checker cannot say.
    fn none_reason(&self, e: &Expr) -> Option<(String, String)> {
        match &e.kind {
            ExprKind::ListFn {
                kind: ListFn::First | ListFn::Last | ListFn::MaxBy | ListFn::MinBy,
                list,
                ..
            } => self.found_none(list),
            ExprKind::Local(id) => match self.inits.get(id.0 as usize) {
                Some(Some(init)) => self.none_reason(init),
                _ => None,
            },
            ExprKind::If {
                then_value,
                else_value,
                ..
            } => {
                let a = self.none_reason(then_value)?;
                (Some(&a) == self.none_reason(else_value).as_ref()).then_some(a)
            }
            ExprKind::Match { arms, .. } => {
                let mut all: Option<(String, String)> = None;
                for arm in arms {
                    let r = self.none_reason(arm.value.as_ref()?)?;
                    match &all {
                        None => all = Some(r),
                        Some(a) if *a == r => {}
                        Some(_) => return None,
                    }
                }
                all
            }
            _ => None,
        }
    }

    /// For a list of what a query found: why it may hold nothing, and what one of
    /// its items is called ("enemy").
    fn found_none(&self, list: &Expr) -> Option<(String, String)> {
        match &list.kind {
            ExprKind::Query { of, region } => {
                let name = match of {
                    QueryOf::Component(c) => self.cx.components[*c as usize].name.clone(),
                    QueryOf::Trait(t) => self.cx.prelude.trait_name(*t),
                };
                let noun = noun_words(&name);
                let reason = if region.is_some() {
                    format!("there may be no {noun} in range.")
                } else {
                    format!("there may be no {noun}.")
                };
                Some((reason, noun))
            }
            ExprKind::ListFn {
                kind: ListFn::Others,
                list,
                ..
            } => self.found_none(list),
            ExprKind::Local(id) => match self.inits.get(id.0 as usize) {
                Some(Some(init)) => self.found_none(init),
                _ => None,
            },
            _ => None,
        }
    }

    /// A value that might be none, used as if it were there (designed:
    /// examples/scripts/04-tower-defense/mistakes/t3).
    fn might_be_none(&mut self, receiver: &Expr) {
        let reason = self.none_reason(receiver);
        let name = match &receiver.kind {
            ExprKind::Local(id) => Some((*id, self.locals[id.0 as usize].name.clone())),
            _ => None,
        };
        let message = match (&name, &reason) {
            (Some((_, n)), Some((why, _))) => format!("`{n}` might be none: {why}"),
            (Some((_, n)), None) => format!("`{n}` might be none."),
            (None, Some((why, _))) => format!("this might be none: {why}"),
            (None, None) => "this might be none.".to_string(),
        };
        // Inside the `if let` that unwraps it, the name it gave is the one to use.
        let unwrapped = name.as_ref().and_then(|(id, _)| {
            self.unwrapping
                .iter()
                .rev()
                .find(|(source, _)| source == id)
                .map(|(_, bound)| bound.clone())
        });
        let range = receiver.range;
        self.report(diag(|| {
            let d = Diagnostic::error("P0329", range, message);
            match (&name, &unwrapped) {
                (Some((_, n)), Some(bound)) => d
                    .help(format!(
                        "Inside `if let {bound} = {n}`, use `{bound}`. It's the same {}, and it's known to be there.",
                        reason.as_ref().map_or("value", |(_, noun)| noun.as_str())
                    ))
                    .fix(format!("Use {bound}"), range, bound.clone()),
                (Some((_, n)), None) => d.help(format!(
                    "Check it first: `if let found = {n} {{ … }}` runs only when there is one, and `found` is it."
                )),
                _ => d.help("Check it first with `if let`, or give a value for when it is missing with `??`."),
            }
        }));
    }

    /// What a list is asked [T3]: `foes.first`, `foes.max_by(foe => foe.progress)`.
    /// A closure is checked where it is written, its parameter an item of the list;
    /// it is not a value, and is never passed on.
    fn list_fn(
        &mut self,
        list: Box<Expr>,
        kind: ListFn,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let item = list.ty.item().unwrap_or(Ty::Error);
        if kind == ListFn::Contains {
            return self.list_contains(list, item, n, call, range);
        }
        // A new list of the same unique values would copy each of them: a list of
        // stacks is looked at, taken from and looped over, never copied [A6; B7].
        if matches!(kind, ListFn::Filter | ListFn::SortBy) && item.is_unique() {
            let (name, what) = (kind.name(), self.a(item));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0906",
                    n.range,
                    format!("`{name}` makes a new list of the same items, and each is {what}, which can't be copied"),
                )
                .help("take the ones you want out with `remove(at:)`, or loop over the list and choose in each turn")
            }));
            return error_expr(range);
        }
        if matches!(kind, ListFn::First | ListFn::Last) {
            return Expr {
                kind: ExprKind::ListFn {
                    kind,
                    list,
                    param: None,
                    arg: None,
                },
                ty: Ty::opt(item),
                range,
            };
        }
        let args = call.unwrap_or(&[]);
        // A closure kept in a `let`, or a function of the component, named where
        // the closure goes [T2; lang-core-1].
        if let [one] = args
            && one.label().is_none()
            && let Some(v) = one.value()
            && let AK::Name(t) = v.kind()
        {
            match self.lookup(&t.text) {
                Some(id) if self.kept.iter().any(|(k, _)| *k == id) => {
                    return self.list_fn_kept(list, kind, n, id, range);
                }
                None if self.component.func(&t.text).is_some() => {
                    return self.list_fn_named(list, kind, n, t, range);
                }
                _ => {}
            }
        }
        let closure = match args {
            [one] if one.label().is_none() => one.value().and_then(|v| match v.kind() {
                AK::Closure { params, body } if params.len() == 1 => Some((params[0], body)),
                _ => None,
            }),
            _ => None,
        };
        let Some((p, body)) = closure else {
            self.args_alone(call);
            let name = kind.name();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0916",
                    n.range,
                    format!("`{name}` takes one closure, which is given each item in turn"),
                )
                .help(format!("as in `foes.{name}(foe => foe.Health.current)`"))
            }));
            return error_expr(range);
        };
        self.list_closure(list, kind, p, body, range)
    }

    /// A list function's closure, checked where it is used: `p` is given each item
    /// of `list` in turn, and `body` is what it gives [T3].
    fn list_closure(
        &mut self,
        list: Box<Expr>,
        kind: ListFn,
        p: &SyntaxToken,
        body: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Expr {
        let item = list.ty.item().unwrap_or(Ty::Error);
        self.scopes.push(Vec::new());
        self.local_name(p);
        let param = self.declare(&p.text, item, false, p.range, None);
        if matches!(item, Ty::Entity | Ty::Player) {
            let carried = self.carried(&list);
            self.withs.push((param, carried, p.range.end));
        }
        let before = self.closure.replace(kind.name());
        let waited = std::mem::replace(&mut self.closure_waits, false);
        let wants =
            matches!(kind, ListFn::Any | ListFn::Filter | ListFn::CountIf).then_some(Ty::Bool);
        let value = match body {
            Some(b) => self.expr(b, wants),
            None => error_expr(range),
        };
        self.closure = before;
        let waits = std::mem::replace(&mut self.closure_waits, waited);
        self.scopes.pop();
        if waits {
            return error_expr(range);
        }
        let ty = match kind {
            ListFn::Any | ListFn::Filter | ListFn::CountIf => {
                self.expect(&value, Ty::Bool, "what the closure gives");
                match kind {
                    ListFn::Any => Ty::Bool,
                    ListFn::CountIf => Ty::Int,
                    _ => list.ty,
                }
            }
            // In the order of the key: a number, a quantity, a moment or a string
            // [lang-core-2].
            ListFn::SortBy => {
                if !sortable(value.ty) {
                    let what = self.a(value.ty);
                    let at = value.range;
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0917",
                            at,
                            format!(
                                "`sort_by` needs something it can put in order, but this is {what}."
                            ),
                        )
                        .help("a number, a quantity, a moment or a string")
                    }));
                }
                list.ty
            }
            // What the closure gives for each item: a list of those [lang-core-2].
            ListFn::Map => {
                if value.ty.is_unique() {
                    let what = self.a(value.ty);
                    let at = value.range;
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0906",
                            at,
                            format!("a list holds values that can be copied, and this is {what}"),
                        )
                    }));
                    return error_expr(range);
                }
                Ty::list(value.ty)
            }
            _ => {
                self.comparable(kind, &value, body);
                Ty::opt(item)
            }
        };
        if value.ty.is_error() {
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::ListFn {
                kind,
                list,
                param: Some(param),
                arg: Some(Box::new(value)),
            },
            ty,
            range,
        }
    }

    /// A closure a `let` keeps, given to a list function: checked here with the
    /// names of the place it was written, its mistakes said at its first use only
    /// [T2; lang-core-1].
    #[inline(never)]
    fn list_fn_kept(
        &mut self,
        list: Box<Expr>,
        kind: ListFn,
        n: &SyntaxToken,
        id: LocalId,
        range: TextRange,
    ) -> Expr {
        let Some(at) = self.kept.iter().position(|(k, _)| *k == id) else {
            return error_expr(range);
        };
        let kept = self.kept[at].1.clone();
        self.kept[at].1.used = true;
        let node = kept.node.clone();
        let mark = self.diags.len();
        let outer = std::mem::replace(&mut self.scopes, kept.scopes);
        let out = match ast::Expr(&node).kind() {
            AK::Closure { params, body } if params.len() == 1 => {
                self.list_closure(list, kind, params[0], body, range)
            }
            _ => {
                let name = kind.name();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0916",
                        n.range,
                        format!("`{name}` takes one closure, which is given each item in turn"),
                    )
                    .help(format!("as in `foes.{name}(foe => foe.Health.current)`"))
                }));
                error_expr(range)
            }
        };
        self.scopes = outer;
        if kept.used {
            self.diags.truncate(mark);
        }
        out
    }

    /// A function of the component given to a list function by its name
    /// (`foes.filter(is_weak)`): the closure that calls it with each item, its
    /// parameter's name the function's own [T2; lang-core-1].
    #[inline(never)]
    fn list_fn_named(
        &mut self,
        list: Box<Expr>,
        kind: ListFn,
        n: &SyntaxToken,
        t: &SyntaxToken,
        range: TextRange,
    ) -> Expr {
        let params: Vec<String> = self
            .component
            .func(&t.text)
            .map(|(_, f)| f.params.iter().map(|p| p.name.clone()).collect())
            .unwrap_or_default();
        let [pname] = params.as_slice() else {
            let (fname, count, list_fn) = (t.text.clone(), params.len(), kind.name());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0916",
                    t.range,
                    format!(
                        "`{list_fn}` gives each item alone, and `{fname}` takes {count} values"
                    ),
                )
                .help(format!(
                    "write the closure: `{list_fn}(x => {fname}(x, …))`"
                ))
            }));
            return error_expr(range);
        };
        let _ = n;
        // `is_weak(foe)`, where the name is written.
        let src = format!("{}({pname})", t.text);
        let parse = Box::new(patina_syntax::parse_expr_at(
            &src,
            t.range.start,
            self.depth,
        ));
        let Some(call) = parse.tree.nodes().find_map(ast::Expr::cast) else {
            return error_expr(range);
        };
        let p = SyntaxToken {
            kind: SyntaxKind::Ident,
            range: t.range,
            text: pname.clone(),
        };
        self.list_closure(list, kind, &p, Some(call), range)
    }

    /// `max_by` and `min_by` put items in order by a number: a plain one or a
    /// quantity. A component is t2's mistake (designed:
    /// examples/scripts/04-tower-defense/mistakes/t2).
    fn comparable(&mut self, kind: ListFn, key: &Expr, written: Option<ast::Expr<'_>>) {
        if key.ty == Ty::Int || key.ty.is_floating() || key.ty.is_error() {
            return;
        }
        let name = kind.name();
        if let (Ty::Remote(ci), Some(w)) = (key.ty, written)
            && let AK::Field { name: Some(c), .. } = w.kind()
        {
            let text = node_text(w);
            let number = self.cx.components[ci as usize]
                .vars
                .iter()
                .find(|v| {
                    (v.ty == Ty::Int || v.ty.is_floating())
                        && !v.name.starts_with(crate::items::TIMER_VAR)
                })
                .map(|v| format!("{text}.{}", v.name));
            self.report(diag(|| {
                let d = Diagnostic::error(
                    "P0917",
                    c.range,
                    format!(
                        "`{name}` needs something it can compare, but `{text}` is a component."
                    ),
                );
                match &number {
                    Some(number) => d
                        .help(format!("Pick a number from it, like `{number}`."))
                        .fix(format!("Use {number}"), w.range(), number.clone()),
                    None => d.help(
                        "Pick a number: one of its vars, or what one of its functions gives.",
                    ),
                }
            }));
            return;
        }
        let what = self.a(key.ty);
        self.report(diag(|| {
            Diagnostic::error(
                "P0917",
                key.range,
                format!("`{name}` needs something it can compare, but this is {what}."),
            )
            .help("a number, or a number with a unit: a time, a distance")
        }));
    }

    /// `entity.nearby(What, within: distance)`: what is near an entity, nearest
    /// first, without the entity itself [T1]. It is `world.all` measured from where
    /// the entity is.
    fn nearby(
        &mut self,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let what = match args.first().and_then(|a| a.value()) {
            Some(first) if args[0].label().is_none() => self.query_of(first),
            _ => None,
        };
        let mut within = None;
        let mut wrong = what.is_none();
        for arg in args.iter().skip(1) {
            let Some(value) = arg.value() else { continue };
            if arg.label().is_some_and(|l| l.text == "within") && within.is_none() {
                let e = self.expr(value, Some(Ty::Distance));
                self.expect(&e, Ty::Distance, "`within`");
                within = Some(e);
            } else {
                self.expr(value, None);
                wrong = true;
            }
        }
        // The entity is read twice (where it is, and which to leave out), so it is
        // a name: `entity`, or a local.
        let simple = matches!(receiver.kind, ExprKind::SelfEntity | ExprKind::Local(_));
        let position = self.cx.prelude.member(Ty::Entity, "position").cloned();
        let (Some(of), Some(within), Some(position), false, true) =
            (what, within, position, wrong, simple)
        else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0913",
                    n.range,
                    "`nearby` takes what to find and how far to look, from `entity` or a name",
                )
                .help("as in `entity.nearby(Enemy, within: 12m)`")
            }));
            return error_expr(range);
        };
        let item = match of {
            QueryOf::Trait(t) => Ty::Thing(t),
            QueryOf::Component(_) => Ty::Entity,
        };
        let who = match receiver.ty {
            Ty::Player => Box::new(Expr {
                kind: ExprKind::BodyOf(receiver),
                ty: Ty::Entity,
                range,
            }),
            _ => receiver,
        };
        let place = Expr {
            kind: ExprKind::HostCall {
                binding: position.id,
                receiver: who.clone(),
                args: Vec::new(),
                missing: None,
            },
            ty: position.result,
            range,
        };
        let found = Expr {
            kind: ExprKind::Query {
                of,
                region: Some((Box::new(within), Box::new(place))),
            },
            ty: Ty::list(item),
            range,
        };
        Expr {
            kind: ExprKind::ListFn {
                kind: ListFn::Others,
                list: Box::new(found),
                param: None,
                arg: Some(who),
            },
            ty: Ty::list(item),
            range,
        }
    }

    /// What `receiver.n` is. A name that is nothing there is reported here.
    fn member_of(&mut self, receiver: &Expr, n: &SyntaxToken, called: bool) -> MemberOf {
        // `by.belta.Gauge`: the component of the mod named first [X1; the owner's
        // decision, 2026-12-05].
        if matches!(receiver.ty, Ty::Entity | Ty::Player)
            && let Some(m) = self.member_mod.take()
        {
            return self.component_by_its_mod(receiver, &m, n);
        }
        if let Some(ci) = self.carried_member(receiver, n) {
            return MemberOf::Carried(ci);
        }
        if receiver.ty.is_error() {
            return MemberOf::Unknown;
        }
        // `ticket.destroy()`: a unique struct's value spent, unless its own type has a
        // function of that name [A6; lang-core-4].
        if called
            && n.text == "destroy"
            && matches!(receiver.ty, Ty::Struct(s) if s.unique)
            && self
                .holder_of(Holder::Struct(receiver.ty), "destroy")
                .is_none()
        {
            return MemberOf::Destroy;
        }
        // A needed component's function: `hinge.toggle()`.
        if let Ty::Component(ci) = receiver.ty {
            return MemberOf::Component(ci);
        }
        // A property of a block read as a type [B6; blocks-1].
        if let Ty::BlockState(_) = receiver.ty {
            return MemberOf::BlockOf;
        }
        // What a string is asked (`key.after(p)`, `key.length`) [rung 13; C02], and a
        // name it doesn't have, unless the host or an `extend` gives it one. Text is
        // sent there too when it is asked one, to say it isn't a string.
        if matches!(receiver.ty, Ty::Str | Ty::Text) {
            if let Some(op) = StrOp::of(&n.text) {
                return MemberOf::Str(Some(op));
            }
            if receiver.ty == Ty::Str
                && self.cx.prelude.member(Ty::Str, &n.text).is_none()
                && self.holder_of(Holder::Extend(Ty::Str), &n.text).is_none()
            {
                return MemberOf::Str(None);
            }
        }
        // `team.add(QuestProgress)`: a component of the mod's added [rung 13].
        if called
            && n.text == "add"
            && (matches!(receiver.ty, Ty::Entity | Ty::Player)
                || matches!(receiver.ty, Ty::Host(h) if h.repr == crate::ty::Repr::Placed))
        {
            return MemberOf::AddComponent;
        }
        // `world.all(…)`.
        if called
            && n.text == "all"
            && self
                .cx
                .prelude
                .global("world")
                .is_some_and(|w| w.result == receiver.ty)
        {
            return MemberOf::Query;
        }
        // `data.revision(Chapter)` [rung 13].
        if called
            && n.text == "revision"
            && self
                .cx
                .prelude
                .global("data")
                .is_some_and(|w| w.result == receiver.ty)
        {
            return MemberOf::DataRevision;
        }
        // `data.all(Chapter)` [Q2].
        if called
            && n.text == "all"
            && self
                .cx
                .prelude
                .global("data")
                .is_some_and(|w| w.result == receiver.ty)
        {
            return MemberOf::DataAll;
        }
        // `world.count(…)`.
        if called
            && n.text == "count"
            && self
                .cx
                .prelude
                .global("world")
                .is_some_and(|w| w.result == receiver.ty)
        {
            return MemberOf::WorldCount;
        }
        // A value that might be none has nothing until it is known to be there.
        if let Ty::Opt(_) = receiver.ty {
            self.might_be_none(receiver);
            return MemberOf::Unknown;
        }
        // A block a query found: what type it is, and where [X5].
        if receiver.ty == Ty::FoundBlock {
            return self.found_block_member(n, called);
        }
        // A thing that offers a trait: what the trait promises, and where it is.
        if let Ty::Thing(t) = receiver.ty {
            return self.thing_member(t, n, called);
        }
        // A struct a data record holds where a trait is wanted (`task.kind`): what
        // the trait promises, called on the struct's own function [Q2; rung 13].
        if let Ty::Trait(t) = receiver.ty {
            return self.trait_value_member(t, n, called);
        }
        if let Ty::List(_) = receiver.ty {
            return self.list_member(n, called);
        }
        if let Ty::Map(_) = receiver.ty {
            return MemberOf::Map;
        }
        // A component of the world itself: `world.Waves` [M1], the mod's own or a
        // dependency's (`world.Mail`, base-items'), whose calls go through the host
        // to the world's carrier [base-lib-3]. The experience's (`experience.Ledger`)
        // and another world's (`crypt.Waves`) alike, on their carriers [O8;
        // experience-worlds].
        if !called
            && matches!(receiver.ty, Ty::Host(_))
            && self.cx.prelude.member(receiver.ty, "carrier").is_some()
            && let Some(ci) = self.component_named(&n.text)
        {
            return MemberOf::WorldComponent(ci as u16);
        }
        // What is near an entity: `entity.nearby(Enemy, within: 12m)` [T1].
        if called && n.text == "nearby" && matches!(receiver.ty, Ty::Entity | Ty::Player) {
            return MemberOf::Nearby;
        }
        // A struct's field or function [A4].
        if let Ty::Struct(s) = receiver.ty {
            if !called && let Some((index, ty)) = s.field(&n.text) {
                return MemberOf::Field(index, ty);
            }
            // A `Script` data names, called: `condition(player)` [Q1; the owner's
            // decision, 2026-12-04].
            if called
                && let Some((index, Ty::Str)) = s.field(&n.text)
                && self
                    .cx
                    .prelude
                    .struct_of(receiver.ty)
                    .is_some_and(|sig| sig.scripts.get(index).copied().unwrap_or(false))
            {
                return MemberOf::Script(index);
            }
            // A held item's plain var: the server's alone [items-1, R12.3].
            if !called && let Some(m) = self.held_plain_var(s, n) {
                return m;
            }
            // Its own function, or one an `extend` adds to it.
            if let Some(ci) = self
                .holder_of(Holder::Struct(receiver.ty), &n.text)
                .or_else(|| self.holder_of(Holder::Extend(receiver.ty), &n.text))
            {
                return MemberOf::HolderFn(ci);
            }
            // The prelude's own, on a struct it declares (`edit.revert()`) [TIER-2
            // A6].
            if let Some(member) = self.host_member_of(receiver.ty, &n.text) {
                return MemberOf::Host(member);
            }
            self.no_struct_member(receiver.ty, &s, n);
            return MemberOf::Unknown;
        }
        // The block a place is in: the host's, as `pos.centre` is [TIER-2 A1].
        if self.is_vec(receiver.ty)
            && !called
            && n.text == "block"
            && let Some(member) = self.host_member_of(receiver.ty, &n.text)
        {
            return MemberOf::Host(member);
        }
        // A place's coordinates, length and direction.
        if self.is_vec(receiver.ty) && !called {
            return MemberOf::Place;
        }
        // A place with another: `v.dot(w)`, `v.without(along: w)` [K14].
        if self.is_vec(receiver.ty) && called && matches!(n.text.as_str(), "dot" | "without") {
            return MemberOf::VecCall;
        }
        // A function an `extend` added to the receiver's type.
        if called
            && self.cx.prelude.member(receiver.ty, &n.text).is_none()
            && let Some(ci) = self.holder_of(Holder::Extend(receiver.ty), &n.text)
        {
            return MemberOf::HolderFn(ci);
        }
        // A component on another entity: `player.CoinPurse.earn(1)`.
        if let Ty::Remote(ci) = receiver.ty {
            return MemberOf::Remote(ci);
        }
        // An item of the mod the local player holds: `me.Wand` [items-1, R12.3].
        if receiver.ty == Ty::Player
            && !called
            && let Some(ci) = self
                .cx
                .components
                .iter()
                .position(|c| c.is(KindClass::PerHandleWithState) && c.name == n.text)
        {
            return self.held_member(receiver, ci, n);
        }
        // A trait a `with` names on the entity (`e.Freezable` after `if let e: Entity
        // with Freezable = x`): the thing on it that offers the trait, bound there
        // [X3; trait-remainders].
        if matches!(receiver.ty, Ty::Entity | Ty::Player)
            && !called
            && let ExprKind::Local(id) = receiver.kind
            && let Some(&(_, _, hidden, t)) = self
                .trait_withs
                .iter()
                .rev()
                .find(|(e, name, ..)| *e == id && *name == n.text)
        {
            return MemberOf::TraitWith(hidden, t);
        }
        // Another entity's component: `player.CoinPurse` [C2].
        if matches!(receiver.ty, Ty::Entity | Ty::Player)
            && !called
            && let Some(ci) = self.component_named(&n.text)
        {
            let held = self.cx.components[ci].name.clone();
            self.require_with(receiver, &held);
            return MemberOf::EntityComponent(ci as u16);
        }
        // After a qualified query (`for belt in world.all(beltworks.Conveyor)`) the
        // value carries the qualification: `belt.Conveyor` is beltworks', where the
        // value is known to carry exactly one component of that name [X1; the
        // owner's decision, 2026-12-04].
        if matches!(receiver.ty, Ty::Entity | Ty::Player)
            && !called
            && let Some(ci) = self.carried_qualified(receiver, &n.text)
        {
            return MemberOf::EntityComponent(ci as u16);
        }
        // A component's name two dependencies share: which is meant? [X1]
        if matches!(receiver.ty, Ty::Entity | Ty::Player)
            && !called
            && let Some(d) = self.component_clash(&n.text, n.range)
        {
            self.report(Box::new(d));
            return MemberOf::Refused;
        }
        // An amount: `balance.merge(coins)`, `coins.value` [O7].
        if let Ty::Amount(_) = receiver.ty {
            return MemberOf::Amount;
        }
        // A stack splits and merges as an amount does, keeping its count [A6].
        if receiver.ty.is_stack() && called && matches!(n.text.as_str(), "split" | "merge") {
            return MemberOf::Amount;
        }
        // An enum value's case name, as players read it: `winner.name`.
        if let Ty::Enum(_) = receiver.ty
            && n.text == "name"
            && !called
        {
            return MemberOf::EnumName;
        }
        let Some(member) = self.host_member_of(receiver.ty, &n.text) else {
            self.no_member(receiver, n, called);
            return MemberOf::Unknown;
        };
        MemberOf::Host(member)
    }

    /// `receiver.m.n` on an entity, `m` naming mod `m`: that mod's component `n` on
    /// it, as `receiver.n` names a component by its bare name; P0438 when the mod
    /// has none [X1; the owner's decision, 2026-12-05].
    fn component_by_its_mod(&mut self, receiver: &Expr, m: &str, n: &SyntaxToken) -> MemberOf {
        if let Some(ci) = self.mod_component(m, &n.text) {
            let held = self.cx.components[ci].name.clone();
            self.require_with(receiver, &held);
            return MemberOf::EntityComponent(ci as u16);
        }
        let written = m.replace('-', "_");
        self.report(diag(|| {
            Diagnostic::error(
                "P0438",
                n.range,
                format!("`{written}` has no component `{}`.", n.text),
            )
            .help("a mod's component is named by its mod when it is a `pub component` of that mod")
        }));
        MemberOf::Refused
    }

    /// What `thing.n` is, for a thing that offers trait `t`: only what the trait
    /// promises can be called, plus `.entity` and `.position` [X3].
    /// What `value.n` is, for a value that is any struct offering trait `t`: only a
    /// function the trait promises, called [Q2].
    fn trait_value_member(&mut self, t: u16, n: &SyntaxToken, called: bool) -> MemberOf {
        let tr = &self.cx.prelude.traits[t as usize];
        // `kind.names`: its struct's names, today's then its old ones, unless the
        // trait promises a function of that name [Q7; versioning-1].
        if !called && n.text == "names" && tr.fns.iter().all(|f| f.name != "names") {
            return MemberOf::TraitNames;
        }
        if let Some(mi) = tr.fns.iter().position(|f| f.name == n.text) {
            if called {
                return MemberOf::TraitFn(t, mi);
            }
            self.report(diag(|| {
                Diagnostic::error(
                    "P0212",
                    n.range,
                    format!("`{}` is a function: call it with `( )`", n.text),
                )
            }));
            return MemberOf::Unknown;
        }
        let (name, fns) = (
            tr.name.clone(),
            tr.fns
                .iter()
                .map(|f| format!("`{}`", f.name))
                .collect::<Vec<_>>(),
        );
        self.report(diag(|| {
            Diagnostic::error("P0438", n.range, format!("A `{name}` has no `{}`.", n.text)).help(
                if fns.is_empty() {
                    format!("`{name}` promises no functions.")
                } else {
                    format!(
                        "You can only call what `{name}` promises: {}.",
                        fns.join(", ")
                    )
                },
            )
        }));
        MemberOf::Unknown
    }

    fn thing_member(&mut self, t: u16, n: &SyntaxToken, called: bool) -> MemberOf {
        let tr = &self.cx.prelude.traits[t as usize];
        let promised = tr.fns.iter().position(|f| f.name == n.text);
        match (promised, called) {
            (Some(mi), true) => return MemberOf::TraitFn(t, mi),
            (Some(_), false) => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0212",
                        n.range,
                        format!("`{}` is a function: call it with `( )`", n.text),
                    )
                }));
                return MemberOf::Unknown;
            }
            (None, false) if n.text == "entity" => return MemberOf::ThingEntity,
            (None, false) if n.text == "block" => return MemberOf::ThingBlock,
            (None, false) if n.text == "position" => {
                if let Some(m) = self.host_member_of(Ty::Entity, "position") {
                    return MemberOf::OfThingEntity(m);
                }
            }
            _ => {}
        }
        let (name, fns) = (
            tr.name.clone(),
            tr.fns
                .iter()
                .map(|f| format!("`{}`", f.name))
                .collect::<Vec<_>>(),
        );
        self.report(diag(|| {
            let promises = if fns.is_empty() {
                format!("`{name}` promises no functions.")
            } else {
                format!(
                    "You can only call what `{name}` promises: {}.",
                    fns.join(", ")
                )
            };
            Diagnostic::error("P0438", n.range, format!("A `{name}` has no `{}`.", n.text)).help(
                format!("{promises} `.entity`, `.block` and `.position` work too."),
            )
        }));
        MemberOf::Unknown
    }

    /// What a found block is asked (`thing.block?…`) [X5]: whether it is a block
    /// type, by the type's name (`.Conveyor`, the mod's own or a dependency's `pub
    /// block`: the same block, or none), `.position`, its centre, and `.cell`, where
    /// it is as a `BlockPos` [A6]. A dependency's
    /// block type is asked by the key its surface names; a name two dependencies
    /// share, written bare, is P0609, as a component's is.
    fn found_block_member(&mut self, n: &SyntaxToken, called: bool) -> MemberOf {
        // `thing.block?.beltworks.Conveyor`: the type named by its mod [X1].
        let module = self.member_mod.take();
        if !called && module.is_none() && n.text == "position" {
            return MemberOf::BlockCentre;
        }
        // `self.cell`: where it is, the cell `world.set_block` takes [A6; the owner's
        // decision, 2026-12-05].
        if !called && module.is_none() && n.text == "cell" {
            return MemberOf::BlockCell;
        }
        // The mod's own block type of the name, a dependency's the file imports
        // under it, or the one dependency's that has it [X1]; named by its mod,
        // that mod's.
        let held = match &module {
            Some(m) => self.cx.prelude.component_name("", Some(m), &n.text),
            None => self.held(&n.text),
        };
        let block = self.cx.components.iter().find(|c| {
            c.is(KindClass::PerHandle)
                    && c.name == held
                    // Named by its mod, that mod's: a dependency's, or the mod's own.
                    && module.as_ref().is_none_or(|m| match &c.foreign {
                        Some(f) => f == m,
                        None => *m == self.cx.prelude.module,
                    })
        });
        if !called && let Some(c) = block {
            // Its type's key: its definition's, or the one its mod's surface names.
            let key = c.block().and_then(|b| b.key.clone());
            if key.is_none()
                && let Some(m) = c.foreign.clone()
            {
                // A surface written before surfaces named blocks' keys.
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0438",
                        n.range,
                        format!("`{m}` doesn't say which block type its `{}` is.", n.text),
                    )
                    .help(format!(
                        "its surface was written before surfaces named blocks' keys: build against a release of `{m}` built since"
                    ))
                }));
            }
            // A block of the mod's own with no definition is reported where it is
            // declared.
            return key.map_or(MemberOf::Unknown, MemberOf::BlockAs);
        }
        if let Some(m) = module {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0438",
                    n.range,
                    format!("`{}` has no block type `{}`.", m.replace('-', "_"), n.text),
                )
                .help("a mod's block type is named by its mod when it is a `pub block` of that mod")
            }));
            return MemberOf::Unknown;
        }
        if !called && let Some((a, b)) = self.cx.prelude.component_clash(&n.text) {
            let d = crate::items::clash_error(&n.text, "block type", a, b, n.range);
            self.report(diag(|| d));
            return MemberOf::Unknown;
        }
        self.report(diag(|| {
            Diagnostic::error("P0438", n.range, format!("A block has no `{}`.", n.text))
                .help(
                    "ask it whether it is a block type by the type's name (`.Conveyor`), or where it is (`.position`, its centre; `.cell`, its `BlockPos`)",
                )
        }));
        MemberOf::Unknown
    }

    /// `world.block_at(p, as: @kind)`: the cell read as that type, typed by the
    /// kind's definition (the binding `World.block_as`, its answer a
    /// [`Ty::BlockState`]) [B6; blocks-1]. Any other member as it is. None,
    /// reported, when the kind is not written out (P0490) or no definition of it
    /// is known (P0499).
    #[inline(never)]
    fn block_as_member(
        &mut self,
        member: Box<crate::prelude::HostMember>,
        args: &[ast::Arg<'_>],
    ) -> Option<Box<crate::prelude::HostMember>> {
        let world = self.cx.prelude.global("world").map(|w| w.result);
        if world != Some(member.receiver) {
            return Some(member);
        }
        let as_arg = args
            .iter()
            .find(|a| a.label().is_some_and(|t| t.text == "as"));
        let name = member.name.clone();
        let member = match (name.as_str(), as_arg.is_some()) {
            ("block_at", true) => match self.cx.prelude.member(member.receiver, "block_as") {
                Some(m) => Box::new(m.clone()),
                None => return Some(member),
            },
            ("block_as", true) => member,
            _ => return Some(member),
        };
        if member.name != "block_as" {
            return Some(member);
        }
        let value = as_arg.and_then(|a| a.value())?;
        let AK::Literal(t) = value.kind() else {
            let at = value.range();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0450",
                    at,
                    "the type a block is read as is written out here, so its properties are known: `as: @base:farmland`",
                )
            }));
            return None;
        };
        if t.kind != SyntaxKind::Asset {
            // Not a type of block at all: the argument's own check says so.
            return Some(member);
        }
        let key = t.text.trim_start_matches('@').to_string();
        if self.cx.assets.block_def(&key).is_none() {
            if !self.cx.assets.has(&key, "block") {
                // No such block: the argument's own check says so.
                return Some(member);
            }
            let at = t.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0499",
                    at,
                    format!(
                        "no definition of `{key}` is known, so its properties can't be read: it is neither this mod's nor a dependency's"
                    ),
                )
                .help(format!(
                    "a block's properties are read from its definition, listed in {}",
                    crate::blocks::DECLARED
                ))
            }));
            return None;
        }
        let mut member = member;
        member.result = Ty::opt(Ty::block_state(&key));
        Some(member)
    }

    /// `requests.send(AuctionHouse.buy, listing: 3, on: house)` in client code
    /// [A7, P6; items-screens-1]: the first argument names a request of one of the
    /// mod's components, written out (P0862 otherwise, P0863 for no such component,
    /// P0864 for no such request); the rest are its handler's values after the
    /// sender, by their names and with their defaults, and `on:`, the entity it is
    /// about, this component's own when it is left out. A record is not sent from
    /// client code (P0865). The call carries the request as `Component.name`.
    #[inline(never)]
    /// `Loot.roll(table)` [B7; blocks-1b]: the stacks a roll gives, a list of
    /// unique values, held where the call is: a `for` loop's list, or kept in a
    /// local and handed on from there (the unique pass follows it, A6). The call's
    /// place in the mod's code goes with it, so the engine draws two calls apart
    /// and a replay draws the same.
    fn loot_roll(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let Some(f) = self.host_fn_head(member, args) else {
            return error_expr(range);
        };
        let mut checked = self.args_with(&f.member.name, &f.params, &f.defaults, args, range);
        checked.push(Expr {
            kind: ExprKind::Str(format!("{}@{}", self.component.name, range.start)),
            ty: Ty::Str,
            range,
        });
        self.host_fn_end(receiver, f, checked, n, range, how)
    }

    /// `analytics.emit("wave.end", wave: 3, won: true)` [TIER-2 A4]: the event's name
    /// written out (P0886), then its fields, each labelled with its key (P0887) and a
    /// bool, an int, a number (a unit's in its base unit) or a string (P0888). The call
    /// carries one string saying all of that (`wave.end,i:wave,b:won`), then the
    /// values.
    #[inline(never)]
    fn analytics_emit(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let first = args.first().filter(|a| a.label().is_none());
        let name = first.and_then(|a| a.value()).map(|v| {
            let at = v.range();
            (self.expr(v, Some(Ty::Str)), at)
        });
        let rest = if first.is_some() { &args[1..] } else { args };
        let good_name = |s: &str| {
            !s.is_empty()
                && s.chars().count() <= ANALYTICS_NAME_CHARS
                && s.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-')
                })
        };
        let named = match &name {
            Some((
                Expr {
                    kind: ExprKind::Str(s),
                    ..
                },
                _,
            )) if good_name(s) => Some(s.clone()),
            _ => None,
        };
        let mut ok = true;
        if named.is_none() {
            let at = name.as_ref().map_or(range, |(_, at)| *at);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0886",
                    at,
                    format!(
                        "an event's name is written out first, of lowercase letters, digits and `_ . -` ({ANALYTICS_NAME_CHARS} at most): `analytics.emit(\"wave.end\", …)`"
                    ),
                )
            }));
            ok = false;
        }
        if rest.len() > ANALYTICS_FIELDS {
            let at = rest[ANALYTICS_FIELDS].value().map_or(range, |v| v.range());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0887",
                    at,
                    format!("an event carries {ANALYTICS_FIELDS} fields at most"),
                )
            }));
            ok = false;
        }
        let mut desc = named.unwrap_or_default();
        let mut values = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for a in rest {
            let Some(v) = a.value() else { continue };
            let at = v.range();
            let e = self.expr(v, None);
            let key = a.label().map(|t| t.text.clone());
            let good_key = key.as_deref().is_some_and(|k| {
                !k.is_empty()
                    && k.chars().count() <= ANALYTICS_KEY_CHARS
                    && k.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            });
            match &key {
                Some(k) if good_key && !seen.contains(k) => seen.push(k.clone()),
                Some(k) if good_key => {
                    let k = k.clone();
                    self.report(diag(|| {
                        Diagnostic::error("P0887", at, format!("the event has `{k}` twice"))
                    }));
                    ok = false;
                    continue;
                }
                _ => {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0887",
                            at,
                            format!(
                                "each field of an event is labelled with its key, of lowercase letters, digits and `_` ({ANALYTICS_KEY_CHARS} at most): `analytics.emit(\"wave.end\", wave: 3)`"
                            ),
                        )
                    }));
                    ok = false;
                    continue;
                }
            }
            let tag = match e.ty {
                Ty::Bool => 'b',
                Ty::Str => 's',
                Ty::Error => {
                    ok = false;
                    continue;
                }
                t => match patina_ir_flat(t) {
                    Some(c) => c,
                    None => {
                        let shown = t.name(&self.cx);
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0888",
                                at,
                                format!("an event's field is a bool, an int, a number or a string, not a `{shown}`"),
                            )
                            .help("send what the team will count: a record's id, a case's name as a string, a count")
                        }));
                        ok = false;
                        continue;
                    }
                },
            };
            desc.push(',');
            desc.push(tag);
            desc.push(':');
            desc.push_str(key.as_deref().unwrap_or_default());
            values.push(e);
        }
        if !ok {
            return error_expr(range);
        }
        let mut checked = vec![Expr {
            kind: ExprKind::Str(desc),
            ty: Ty::Str,
            range,
        }];
        checked.extend(values);
        let f = Box::new(HostFn {
            member,
            params: Vec::new(),
            defaults: Vec::new(),
        });
        self.host_fn_end(receiver, f, checked, n, range, how)
    }

    fn request_send(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let first = args
            .first()
            .filter(|a| a.label().is_none())
            .and_then(|a| a.value());
        let named = first.as_ref().and_then(|v| match v.kind() {
            AK::Field {
                base: Some(b),
                name: Some(r),
            } => match b.kind() {
                AK::Name(c) => Some((c.text.clone(), r.text.clone(), v.range())),
                _ => None,
            },
            _ => None,
        });
        let Some((comp, req, at)) = named else {
            let at = first.as_ref().map_or(range, |v| v.range());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0862",
                    at,
                    "`requests.send` names the request first, written out: `requests.send(AuctionHouse.buy, …)`",
                )
            }));
            self.args_alone(Some(args.get(1..).unwrap_or(&[])));
            return error_expr(range);
        };
        let Some(ci) = self
            .component_named(&comp)
            .filter(|ci| self.cx.components[*ci].foreign.is_none())
        else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0863",
                    at,
                    format!("`{comp}` is not one of this mod's components: client code sends only to its own mod's requests"),
                )
            }));
            self.args_alone(Some(&args[1..]));
            return error_expr(range);
        };
        let Some(h) = self.cx.components[ci]
            .handlers
            .iter()
            .find(|h| h.request.as_deref() == Some(req.as_str()))
            .cloned()
        else {
            let have: Vec<String> = self.cx.components[ci]
                .handlers
                .iter()
                .filter_map(|h| h.request.clone())
                .collect();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0864",
                    at,
                    format!("`{comp}` has no request `{req}`"),
                )
                .help(match have.is_empty() {
                    true => format!("`{comp}` handles no request: give it `on request {req}(player: Player, …)`"),
                    false => format!("its requests: {}", have.join(", ")),
                })
            }));
            self.args_alone(Some(&args[1..]));
            return error_expr(range);
        };
        // Its values, after the sender.
        let mut params: Vec<(String, Ty)> = Vec::new();
        let mut defaults: Vec<Option<Const>> = Vec::new();
        for p in h.params.iter().skip(1) {
            let inner = match p.ty {
                Ty::Opt(t) => *t,
                t => t,
            };
            if matches!(inner, Ty::Struct(_)) {
                let pn = p.name.clone();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0865",
                        at,
                        format!("`{req}`'s `{pn}` is a record, which client code does not send yet"),
                    )
                    .help("a screen's button sends a record by its id; from client code send its id as a `string`")
                }));
                self.args_alone(Some(&args[1..]));
                return error_expr(range);
            }
            params.push((p.label.clone().unwrap_or_else(|| p.name.clone()), p.ty));
            defaults.push(p.default.clone());
        }
        // `on:` is apart from the values: this component's entity when left out.
        let on_arg = args[1..]
            .iter()
            .copied()
            .find(|a| a.label().is_some_and(|t| t.text == "on"));
        let values: Vec<ast::Arg<'_>> = args[1..]
            .iter()
            .copied()
            .filter(|a| a.label().is_none_or(|t| t.text != "on"))
            .collect();
        let mut checked = vec![Expr {
            kind: ExprKind::Str(format!("{comp}.{req}")),
            ty: Ty::Str,
            range: at,
        }];
        checked.extend(self.args_with(&req, &params, &defaults, &values, range));
        let on = match on_arg {
            Some(a) => self
                .args_with(
                    "send",
                    &[("on".to_string(), Ty::Entity)],
                    &[None],
                    &[a],
                    range,
                )
                .pop()
                .unwrap_or_else(|| error_expr(range)),
            None => Expr {
                kind: ExprKind::SelfEntity,
                ty: Ty::Entity,
                range,
            },
        };
        checked.push(on);
        let f = Box::new(HostFn {
            member,
            params: Vec::new(),
            defaults: Vec::new(),
        });
        self.host_fn_end(receiver, f, checked, n, range, how)
    }

    /// `open_screen(@game:auction, on: house)` [C5, P6; items-screens-1]: the screen
    /// is written out (P0870), so what it is about is known from its document; a
    /// screen about an entity takes it `on:` (P0866), any other refuses `on:`
    /// (P0867); a team's screen opens on the team (P0868, and never from client
    /// code); a block's is not opened from scripts yet (P0869). The call carries the
    /// subject's place in [`SCREEN_SUBJECTS`] after its arguments.
    #[inline(never)]
    fn screen_open(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let (params, defaults) = host_params(&member);
        let key = args
            .first()
            .and_then(|a| a.value())
            .and_then(|v| match v.kind() {
                AK::Literal(t) if t.kind == SyntaxKind::Asset => {
                    Some((t.text.trim_start_matches('@').to_string(), t.range))
                }
                _ => None,
            });
        // A screen about a block, opened for a player from that block's own code
        // `on: block`: the prelude's `open_block_screen` [screens-text-1].
        if let Some(hidden) = self.block_screen(&key, &member, args) {
            let (params, defaults) = host_params(&hidden);
            let checked = self.args_with(&hidden.name, &params, &defaults, args, range);
            let f = Box::new(HostFn {
                member: Box::new(hidden),
                params: Vec::new(),
                defaults: Vec::new(),
            });
            return self.host_fn_end(receiver, f, checked, n, range, how);
        }
        let checked = self.args_with(&member.name, &params, &defaults, args, range);
        let Some((key, at)) = key else {
            let at = args
                .first()
                .and_then(|a| a.value())
                .map_or(range, |v| v.range());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0870",
                    at,
                    "the screen opened is written out (`@game:auction`), so what it is about is known",
                )
            }));
            return error_expr(range);
        };
        // An unknown screen: its argument's own check says so.
        let subject = SCREEN_SUBJECTS
            .iter()
            .chain(std::iter::once(&"block"))
            .find(|s| self.cx.assets.has(&format!("{key}#{s}"), "screen_subject"))
            .copied();
        let Some(subject) = subject else {
            return error_expr(range);
        };
        let on_given = args
            .iter()
            .any(|a| a.label().is_some_and(|t| t.text == "on"));
        let on_team = member.target.as_deref() == Some("guest:screen.open_team");
        let client = self.component.client.is_some();
        let refusal: Option<(&'static str, String, Option<String>)> = match subject {
            "block" if client => Some((
                "P0869",
                format!("`@{key}` is about a block: client code doesn't open one"),
                None,
            )),
            "block" => Some((
                "P0869",
                format!(
                    "`@{key}` is about a block: it opens for one player from that block's own code, `on: block`"
                ),
                Some(format!(
                    "`player.open_screen(@{key}, on: block)` in the block's `on use` or another of its handlers"
                )),
            )),
            "entity" if !on_given => Some((
                "P0866",
                format!("`@{key}` is about an entity: open it `on:` the one it shows"),
                Some(format!("`{}(@{key}, on: thing)`", member.name)),
            )),
            "entity" => None,
            "team" if client => Some((
                "P0868",
                format!("`@{key}` is about a team: client code doesn't open one"),
                None,
            )),
            "team" if !on_team => Some((
                "P0868",
                format!("`@{key}` is about a team: open it on the team"),
                Some(format!(
                    "`team.open_screen(@{key})` opens it for each of its players"
                )),
            )),
            _ if on_given => Some((
                "P0867",
                format!("`@{key}` is about the {subject}, not an entity: it takes no `on:`"),
                None,
            )),
            _ => None,
        };
        if let Some((code, words, help)) = refusal {
            self.report(diag(|| {
                let d = Diagnostic::error(code, at, words);
                match help {
                    Some(h) => d.help(h),
                    None => d,
                }
            }));
            return error_expr(range);
        }
        if subject == "entity" {
            // Client code opens a screen about an entity with what this machine has:
            // never one that shows a `sync(viewers)` var, which only the players the
            // server opened a screen for have [P6; the owner's decision, 2026-12-05].
            if client && let Some((comp, var)) = self.screen_shows_viewers(&key) {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0891",
                        at,
                        format!(
                            "`@{key}` shows `{comp}.{var}`, which is `sync(viewers)`: only the players the server opened a screen for have it, so client code doesn't open this screen"
                        ),
                    )
                    .help(format!(
                        "open it from server code: send a request whose handler calls `player.open_screen(@{key}, on: …)`"
                    ))
                }));
                return error_expr(range);
            }
            // `on:` carries what the screen needs, as a parameter's `with` asks [C5].
            if let Some(on) = checked.get(1) {
                self.on_carries(&key, on);
            }
        }
        let place = SCREEN_SUBJECTS
            .iter()
            .position(|s| *s == subject)
            .unwrap_or(0);
        let mut checked = checked;
        checked.push(Expr {
            kind: ExprKind::Int(place as i64),
            ty: Ty::Int,
            range: at,
        });
        let f = Box::new(HostFn {
            member,
            params: Vec::new(),
            defaults: Vec::new(),
        });
        self.host_fn_end(receiver, f, checked, n, range, how)
    }

    /// The mod's component (own or a dependency's, by the name the mod holds it under)
    /// whose engine key is `key` (`game:auction_house`).
    fn component_keyed(&self, key: &str) -> Option<String> {
        let prelude = self.cx.prelude;
        let own = prelude.key_ns(&prelude.module);
        self.cx
            .components
            .iter()
            .filter(|c| c.is_attached() && c.foreign.is_none())
            .find(|c| format!("{own}:{}", crate::items::snake(&c.name)) == key)
            .map(|c| c.name.clone())
            .or_else(|| {
                prelude
                    .dep_components
                    .iter()
                    .find(|(m, n, _)| {
                        format!("{}:{}", prelude.key_ns(m), crate::items::snake(n)) == key
                    })
                    .map(|(_, _, held)| held.clone())
            })
    }

    /// The first `sync(viewers)` var screen `key` shows, by its component's name and
    /// the var's: what the build read of the screen's bindings (its own screens' and
    /// its dependencies'), against the mod's own components and the vars its
    /// dependencies' surfaces mark [P6; A5].
    fn screen_shows_viewers(&self, key: &str) -> Option<(String, String)> {
        let prefix = format!("{key}#");
        let mut paths: Vec<&str> = self
            .cx
            .assets
            .iter()
            .filter(|(_, kind)| *kind == "screen_bind")
            .filter_map(|(k, _)| k.strip_prefix(prefix.as_str()))
            .collect();
        paths.sort_unstable();
        paths.into_iter().find_map(|path| {
            // A list source (`all(game:score, …)`) shows no var of its own.
            if path.starts_with("all(") || path.starts_with("members(") {
                return None;
            }
            let bound = path.rsplit('/').next().unwrap_or(path);
            let mut chain = bound.split('.');
            let comp_key = chain.next()?;
            if let Some(var) = bound.split('.').nth(1)
                && self
                    .cx
                    .prelude
                    .dep_viewers
                    .contains(&format!("{comp_key}.{var}"))
            {
                return Some((comp_key.to_string(), var.to_string()));
            }
            let comp = self.component_keyed(comp_key)?;
            let var = chain.next()?;
            let c = self
                .cx
                .components
                .iter()
                .find(|c| c.is_attached() && c.foreign.is_none() && c.name == comp)?;
            let (_, v) = c.var(var)?;
            (v.audience == crate::items::Audience::Viewers).then(|| (comp, var.to_string()))
        })
    }

    /// `open_screen(@key, on: x)`: `x` carries the component the screen's document
    /// says it is about (`subject: Entity(with: "game:stall")`), as a parameter's
    /// `with` asks: P0212 where it is known not to [C5].
    fn on_carries(&mut self, key: &str, on: &Expr) {
        let prefix = format!("{key}#");
        let Some(with) = self
            .cx
            .assets
            .iter()
            .filter(|(_, kind)| *kind == "screen_with")
            .find_map(|(k, _)| k.strip_prefix(prefix.as_str()))
            .map(str::to_string)
        else {
            return;
        };
        let Some(comp) = self.component_keyed(&with) else {
            return;
        };
        let on = match &on.kind {
            ExprKind::Some(x) => x.as_ref(),
            _ => on,
        };
        if on.ty == Ty::Error || self.carries(on, &comp) != Some(false) {
            return;
        }
        let needs = format!("`@{key}` is about an entity with a {comp}");
        if !self.missing_with_at_local(on, &comp, Some((on.range, needs.clone()))) {
            self.missing_with_here(
                on.range,
                &comp,
                format!("this might not have a {comp}, and {needs}"),
            );
        }
    }

    /// The prelude's `Player.open_block_screen`, when this is `player.open_screen(@s,
    /// on: block)` in a block's own server code and `@s` is about a block
    /// [screens-text-1]. Anything else about a block is P0869 in [`Self::screen_open`].
    fn block_screen(
        &self,
        key: &Option<(String, TextRange)>,
        member: &crate::prelude::HostMember,
        args: &[ast::Arg<'_>],
    ) -> Option<crate::prelude::HostMember> {
        let (key, _) = key.as_ref()?;
        let about_block = self
            .cx
            .assets
            .has(&format!("{key}#block"), "screen_subject");
        let on_block = args
            .iter()
            .find(|a| a.label().is_some_and(|t| t.text == "on"))
            .and_then(|a| a.value())
            .is_some_and(|v| matches!(v.kind(), AK::Name(t) if t.text == "block"));
        let here = self.component.is(KindClass::PerHandle) && self.component.client.is_none();
        (about_block && on_block && here && member.target.as_deref() == Some("guest:screen.open"))
            .then(|| {
                self.cx
                    .prelude
                    .member(Ty::Player, "open_block_screen")
                    .cloned()
            })
            .flatten()
    }

    /// `soil.moisture`: a property of a block read as a type, typed from that
    /// type's definition as `block.stage` is from the run's [B6; blocks-1].
    #[inline(never)]
    fn block_of(
        &mut self,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let Ty::BlockState(key) = receiver.ty else {
            return error_expr(range);
        };
        let key: String = (*key).clone();
        let Some(def) = self.cx.assets.block_def(&key) else {
            return error_expr(range);
        };
        let file = def.file_name().to_string();
        let found = def
            .properties
            .iter()
            .find(|p| p.name == n.text)
            .map(|p| p.kind.clone());
        let names: Vec<String> = def.properties.iter().map(|p| p.name.clone()).collect();
        if call.is_some() {
            self.args_alone(call);
            let at = n.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0464",
                    at,
                    format!("`{key}`'s `{}` is a property, read without `()`", n.text),
                )
            }));
            return error_expr(range);
        }
        let ty = match found {
            Some(crate::blocks::PropKind::Int { .. }) => Ty::Int,
            Some(crate::blocks::PropKind::Bool) => Ty::Bool,
            Some(crate::blocks::PropKind::Enum(cases)) => {
                let cases = cases.join(", ");
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0463",
                        n.range,
                        format!(
                            "a property that names its values (`{}`: {cases}) isn't built in this compiler yet",
                            n.text
                        ),
                    )
                }));
                return error_expr(range);
            }
            None => {
                let close = closest(&n.text, names.iter().map(String::as_str)).map(str::to_string);
                let listed = if names.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", names.join(", "))
                };
                self.report(diag(|| {
                    let d = Diagnostic::error(
                        "P0464",
                        n.range,
                        format!(
                            "`{key}` has no `{}`: its properties are those of {file}{listed}",
                            n.text
                        ),
                    );
                    match close {
                        Some(c) => d.help(format!("did you mean `{c}`?")).fix(
                            format!("change it to `{c}`"),
                            n.range,
                            c,
                        ),
                        None => d,
                    }
                }));
                return error_expr(range);
            }
        };
        Expr {
            kind: ExprKind::BlockOf {
                value: receiver,
                key,
                name: n.text.clone(),
            },
            ty,
            range,
        }
    }

    /// `brain.recall(@k)`, `brain.remember(@k, value: v, for: t)` and
    /// `brain.forget(@k)`, typed by the kind data declares: `member` with its
    /// value's type the kind's [H6]. Any other member as it is. None, reported,
    /// when the kind is not written out, is one the creature's brain doesn't list,
    /// or is of a type this compiler doesn't read.
    fn memory_member(
        &mut self,
        member: Box<crate::prelude::HostMember>,
        args: &[ast::Arg<'_>],
    ) -> Option<Box<crate::prelude::HostMember>> {
        let brain_ty = self.cx.prelude.host_ty("Brain");
        if brain_ty != Some(member.receiver)
            || !matches!(member.name.as_str(), "recall" | "remember" | "forget")
        {
            return Some(member);
        }
        let first = args.first().and_then(|a| a.value())?;
        let AK::Literal(t) = first.kind() else {
            let at = first.range();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0489",
                    at,
                    "a memory's kind is written out here, so its type is known: `@game:friend`",
                )
            }));
            return None;
        };
        if t.kind != SyntaxKind::Asset {
            // Not a kind at all: the argument's own check says so.
            return Some(member);
        }
        let key = t.text.trim_start_matches('@');
        let (assets, component) = (self.cx.assets, self.component);
        let Some(kind) = assets.memory_kind(key) else {
            // No such kind: the argument's own check says so.
            return Some(member);
        };
        // The creature's brains: those that name one of the component's members
        // [open question 9]. With none, any kind the mod declares.
        let brains: Vec<&crate::brains::BrainDef> = assets
            .brains()
            .filter(|b| component.brains.contains(&b.key))
            .collect();
        if let Some(b) = brains.first()
            && !brains.iter().any(|b| {
                crate::brains::memories_of(assets, &b.key)
                    .iter()
                    .any(|m| m == key)
            })
        {
            let creature = b.key.rsplit(':').next().unwrap_or(&b.key).replace('_', " ");
            let (file, at) = (b.file_name().to_string(), t.range);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0487",
                    at,
                    format!("the {creature}'s brain ({file}) doesn't remember `{key}`: add it to its `memories`"),
                )
            }));
            return None;
        }
        use crate::brains::MemoryType as M;
        // A tick is how long ago it was, on the play clock; a list of entities a
        // list [H6; creatures-1].
        let value = match &kind.value {
            M::Entity => Some(Ty::Entity),
            M::Position => self.cx.prelude.ty("Vec3"),
            M::Flag => Some(Ty::Bool),
            M::Int => Some(Ty::Int),
            M::Number => Some(Ty::Float),
            M::Tick => Some(Ty::Time),
            M::EntityList(_) => Some(Ty::list(Ty::Entity)),
            // A tag, by its key: the engine keeps its id [engine E2; creatures-1b].
            M::Tag => self.cx.prelude.host_ty("Tag"),
            M::Unknown(_) => None,
        };
        let Some(value) = value else {
            let what = match &kind.value {
                M::Unknown(n) => format!("`{n}`"),
                _ => String::new(),
            };
            let at = t.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0488",
                    at,
                    format!(
                        "`{key}` remembers {what}, which this compiler can't read or write yet"
                    ),
                )
                .help("a memory of an entity, a list of entities, a place, a flag, an int, a number, a tick or a tag works")
            }));
            return None;
        };
        let mut member = member;
        match member.name.as_str() {
            "recall" => member.result = Ty::opt(value),
            "remember" => {
                if let Some(p) = member.params.get_mut(1) {
                    p.ty = value;
                }
            }
            _ => {}
        }
        Some(member)
    }

    /// The host binding `member` on `receiver`, with its checked arguments.
    // Its own frame: `member` calls it on every host call, a level of the nested
    // calls (call K).
    #[inline(never)]
    fn host_call_of(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        args: Vec<Expr>,
        at: TextRange,
        range: TextRange,
    ) -> Expr {
        // Editor code's calls [E4, E5]: s1, a brush's change to the world, and s3, a
        // handle's drag that names no setting.
        if self.component.on_editor() && self.editor_call_refused(&receiver, &member, &args, at) {
            return error_expr(range);
        }
        // The host is given a struct, by its type's name; a trait value (a generic
        // function's parameter) isn't passed to it [X3].
        for a in &args {
            if let Ty::Trait(t) = a.ty
                && !matches!(a.kind, ExprKind::ToTrait { .. })
            {
                let tn = self.cx.prelude.trait_name(t);
                let fname = member.name.clone();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0423",
                        a.range,
                        format!("`{fname}` takes a struct that offers `{tn}`, not a `{tn}` value"),
                    )
                    .help("pass the struct itself, where its type is known")
                }));
                return error_expr(range);
            }
        }
        let missing = self.missing(&member, at);
        // Client code's `play_cue` plays on this machine and gives the cue, which
        // `stop` ends; elsewhere it gives nothing [P6; owner 2026-11-21; tags-and-cues].
        let ty = match member.target.as_deref() {
            Some(PLAY_CUE) if self.component.client.is_some() => {
                self.cx.prelude.host_ty("Cue").unwrap_or(member.result)
            }
            _ => member.result,
        };
        Expr {
            kind: ExprKind::HostCall {
                binding: member.id,
                receiver: Box::new(body_of(*receiver, member.receiver)),
                args,
                missing,
            },
            ty,
            range,
        }
    }

    /// `brain.keep_awake = true`: a host member that is set and never read [H7;
    /// creatures-1], as a call of it with the value. None when the place is no
    /// such member (only a name some `host set` has is looked at).
    fn host_set(
        &mut self,
        place: ast::Expr<'_>,
        op: &SyntaxToken,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Option<Option<Stmt>> {
        let AK::Field {
            base: Some(base),
            name: Some(n),
        } = place.kind()
        else {
            return None;
        };
        let prelude = self.cx.prelude;
        if !prelude
            .all_members()
            .any(|m| m.kind == MemberKind::Set && m.name == n.text)
        {
            return None;
        }
        let receiver = self.expr(base, None);
        // A member both read and set (`brain.style`) is two of one name: the one set.
        let member = self
            .cx
            .prelude
            .members_of(receiver.ty)
            .find(|m| m.kind == MemberKind::Set && m.name == n.text)
            .map(|m| Box::new(m.clone()))?;
        if op.text != "=" {
            let at = op.range;
            let name = n.text.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0227",
                    at,
                    format!("`{name}` is set with `=`: the engine keeps no answer to change"),
                )
            }));
            return Some(None);
        }
        let ty = member.params.first().map_or(Ty::Error, |p| p.ty);
        let value = self.expr(value?, Some(ty));
        self.expect(&value, ty, &format!("`{}`", n.text));
        let call = self.host_call_of(Box::new(receiver), member, vec![value], n.range, range);
        Some(Some(Stmt::Expr(call)))
    }

    /// A host member that is not a call with arguments: a value read, or a value
    /// called or a function not called, which are mistakes.
    fn host_value(
        &mut self,
        receiver: Box<Expr>,
        member: Box<crate::prelude::HostMember>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        match (member.kind, call) {
            (MemberKind::Let, Some(_)) => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0211",
                        n.range,
                        format!(
                            "`{}` is a value, not a function: leave out the `( )`",
                            n.text
                        ),
                    )
                }));
                error_expr(range)
            }
            (MemberKind::Fn, None) => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0212",
                        n.range,
                        format!("`{}` is a function: call it with `( )`", n.text),
                    )
                }));
                error_expr(range)
            }
            (MemberKind::Let, None) | (MemberKind::Fn, Some(_)) => {
                self.host_call_of(receiver, member, Vec::new(), n.range, range)
            }
            (MemberKind::Set, _) => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0226",
                        n.range,
                        format!(
                            "`{}` is set, not read: the engine keeps no answer to read",
                            n.text
                        ),
                    )
                    .help(format!("set it: `… .{} = …`", n.text))
                }));
                error_expr(range)
            }
        }
    }

    /// The host's member `name` of `ty`, if it has one.
    fn host_member_of(&self, ty: Ty, name: &str) -> Option<Box<crate::prelude::HostMember>> {
        self.cx
            .prelude
            .member(ty, name)
            .map(|m| Box::new(m.clone()))
    }

    /// The host gives `receiver`'s type no member `n` (see [`Self::member`]).
    fn no_member(&mut self, receiver: &Expr, n: &SyntaxToken, called: bool) {
        // Something only players have, on a parameter that could be any entity.
        if let Some(id) = self.unfiltered_param(receiver)
            && self.cx.prelude.member(Ty::Player, &n.text).is_some()
        {
            self.player_only.push((id, n.text.clone(), called));
            return;
        }
        let known: Vec<String> = self
            .cx
            .prelude
            .members_of(receiver.ty)
            .map(|m| m.name.clone())
            .collect();
        let what = self.a(receiver.ty);
        let (code, msg) = if called {
            ("P0206", format!("{what} has no function `{}`", n.text))
        } else {
            ("P0205", format!("{what} has no field `{}`", n.text))
        };
        let mut d = Diagnostic::error(code, n.range, msg);
        if let Some(c) = closest(&n.text, known.iter().map(String::as_str)) {
            d = d.help(format!("did you mean `{c}`?")).fix(
                format!("change it to `{c}`"),
                n.range,
                c.to_string(),
            );
        }
        self.diags.push(d);
    }

    /// `condition(player)`: a struct's `Script` field, which data names
    /// (`Script("world.Homes.has_bed")`), called with a player for a `bool`: the
    /// world component's function the value names, on the world's carrier [Q1; the
    /// owner's decision, 2026-12-04]. Which functions it can be is what the mod's
    /// data names ([`crate::data::script_targets`]).
    #[inline(never)]
    fn script_call(
        &mut self,
        receiver: Box<Expr>,
        index: usize,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let Some(first) = args.first() else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0313",
                    n.range,
                    format!(
                        "`{}` is a `Script`: it is called with a player, `{}(player)`",
                        n.text, n.text
                    ),
                )
            }));
            return error_expr(range);
        };
        if let Some(l) = first.label() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0314",
                    l.range,
                    "a `Script` is given its player without a label",
                )
            }));
        }
        self.extra_args(&n.text, 1, &args[1..]);
        let player = match first.value() {
            Some(v) => self.expr(v, Some(Ty::Player)),
            None => error_expr(range),
        };
        self.expect(&player, Ty::Player, "a `Script`'s player");
        let targets =
            crate::data::script_targets(&self.cx.prelude.data_scripts, self.cx.components);
        let name = self.declare("script#", Ty::Str, false, n.range, None);
        let who = self.declare("player#", Ty::Player, false, n.range, None);
        let Some(pick) = crate::data::script_call(
            self.cx.prelude,
            self.cx.components,
            &targets,
            name,
            who,
            range,
        ) else {
            return error_expr(range);
        };
        Expr {
            kind: ExprKind::If {
                cond: Box::new(Expr {
                    kind: ExprKind::Bool(true),
                    ty: Ty::Bool,
                    range,
                }),
                then: vec![
                    Stmt::Let {
                        local: name,
                        init: field_of(receiver, index, Ty::Str, range),
                        range,
                    },
                    Stmt::Let {
                        local: who,
                        init: player,
                        range,
                    },
                ],
                then_value: Box::new(pick),
                otherwise: Vec::new(),
                else_value: Box::new(Expr {
                    kind: ExprKind::Bool(false),
                    ty: Ty::Bool,
                    range,
                }),
            },
            ty: Ty::Bool,
            range,
        }
    }

    /// `v.dot(w)`: a plain number; `v.without(along: w)`: `v` less its part along
    /// `w` [K14; base-lib-4].
    #[inline(never)]
    fn vec_call(
        &mut self,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let ty = receiver.ty;
        let (op, label, out) = if n.text == "dot" {
            (VecWith::Dot, "other", Ty::Float)
        } else {
            (VecWith::Without, "along", ty)
        };
        let mut checked = self.args_with(&n.text, &[(label.to_string(), ty)], &[None], args, range);
        let Some(other) = checked.pop().filter(|_| checked.is_empty()) else {
            return error_expr(range);
        };
        Expr {
            kind: ExprKind::VecWith(op, receiver, Box::new(other)),
            ty: out,
            range,
        }
    }

    fn vec_member(&mut self, receiver: Box<Expr>, n: &SyntaxToken, range: TextRange) -> Expr {
        let dist = Ty::Distance;
        let (kind, ty) = match n.text.as_str() {
            "x" | "y" | "z" => {
                let index = match n.text.as_str() {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                (
                    ExprKind::Field {
                        base: receiver,
                        index,
                    },
                    dist,
                )
            }
            "length" => (ExprKind::VecOp(VecOp::Length, receiver), dist),
            "normal" => {
                let ty = receiver.ty;
                (ExprKind::VecOp(VecOp::Normal, receiver), ty)
            }
            _ => {
                let mut d = Diagnostic::error(
                    "P0205",
                    n.range,
                    format!("a Vec3 has no field `{}`", n.text),
                );
                if let Some(c) = closest(&n.text, ["x", "y", "z", "length", "normal"].into_iter()) {
                    d = d.help(format!("did you mean `{c}`?")).fix(
                        format!("change it to `{c}`"),
                        n.range,
                        c.to_string(),
                    );
                }
                self.diags.push(d);
                return error_expr(range);
            }
        };
        Expr { kind, ty, range }
    }

    /// A struct has no field or function `n` (see [`Self::member`]).
    fn no_struct_member(&mut self, ty: Ty, s: &crate::ty::StructTy, n: &SyntaxToken) {
        let mut known: Vec<&str> = s.fields.iter().map(|(f, _)| f.as_str()).collect();
        if let Some(ci) = self.holder_index(Holder::Struct(ty)) {
            known.extend(self.cx.components[ci].fns.iter().map(|f| f.name.as_str()));
        }
        let mut d = Diagnostic::error(
            "P0205",
            n.range,
            format!("`{}` has no field or function `{}`", s.name, n.text),
        );
        // The engine's type of the name has it: the mod's own hides it, and
        // `engine.` reaches it [the owner's decision, 2026-12-04].
        let prelude = self.cx.prelude;
        if prelude.shadowed.contains(&s.name)
            && prelude
                .host_ty(&s.name)
                .is_some_and(|h| prelude.member(h, &n.text).is_some())
        {
            let host = prelude.words().host();
            self.diags.push(d.help(format!(
                "`{0}` here is this mod's own struct, which hides the {1}: write `{2}.{0}.{3}` for the {1}",
                s.name, host.possessive, host.qualifier, n.text
            )));
            return;
        }
        if let Some(c) = closest(&n.text, known.into_iter()) {
            d = d.help(format!("did you mean `{c}`?")).fix(
                format!("change it to `{c}`"),
                n.range,
                c.to_string(),
            );
        }
        self.diags.push(d);
    }

    /// The struct whose function this is, if it is one.
    fn self_struct(&self) -> Option<Ty> {
        match self.component.holder {
            Holder::Struct(t) | Holder::Extend(t @ Ty::Struct(_)) => Some(t),
            _ => None,
        }
    }

    /// The type or component the body belongs to, for messages: `Pull.step`.
    fn holder_name(&self) -> String {
        self.component.name.clone()
    }

    fn is_vec(&self, ty: Ty) -> bool {
        matches!(ty, Ty::Host(h) if h.repr == crate::ty::Repr::Point)
    }

    /// The index of the holder of a struct's or extended type's functions.
    fn holder_index(&self, holder: Holder) -> Option<usize> {
        self.cx.components.iter().position(|c| c.holder == holder)
    }

    /// The file holder with the top-level function `name` [D4], if one has it.
    fn top_fn(&self, name: &str) -> Option<usize> {
        self.cx
            .components
            .iter()
            .position(|c| c.is_free() && c.func(name).is_some())
    }

    /// The top-level constant `name` [D4], if a file of the mod has one.
    fn top_const(&self, name: &str) -> Option<crate::items::SettingSig> {
        self.cx
            .components
            .iter()
            .filter(|c| c.is_free())
            .find_map(|c| c.constant(name).cloned())
    }

    /// The holder of `holder`'s function `name`, if it has one.
    fn holder_of(&self, holder: Holder, name: &str) -> Option<usize> {
        self.cx
            .components
            .iter()
            .position(|c| c.holder == holder && c.func(name).is_some())
    }

    /// `value.f(…)` for function `f` of holder `ci` (a struct's or an extended
    /// type's): the value is the call's first argument, `self` [A4].
    fn holder_call(
        &mut self,
        ci: usize,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let target = match self.holder_target(ci, n, call, range) {
            Lookup::Found(t) => t,
            Lookup::Done(e) => return *e,
            Lookup::Unknown => {
                self.args_alone(call);
                return error_expr(range);
            }
        };
        let checked = if target.rest {
            self.args_rest(&target, call.unwrap_or_default(), range)
        } else {
            self.args_with(
                &target.fname,
                &target.params,
                &target.defaults,
                call.unwrap_or_default(),
                range,
            )
        };
        self.args_carry(&target, &checked);
        self.holder_call_of(ci, target, receiver, checked, n, range, how)
    }

    /// [`Self::holder_call`]'s call, its arguments checked: a dependency's `extend`
    /// function is called through the host as a free function of its mod, on the value
    /// it extends, an entity's (`entity.motion`) [K2c; base-lib-4, Q8]; any other is the
    /// mod's own, its receiver first. Out of line, so `holder_call`, a level of every
    /// nested call on a value, keeps one way out in its frame (call K).
    #[inline(never)]
    #[allow(clippy::too_many_arguments)] // reason: holder_call's state, handed on whole
    fn holder_call_of(
        &mut self,
        ci: usize,
        target: Box<CallTarget>,
        receiver: Box<Expr>,
        mut checked: Vec<Expr>,
        n: &SyntaxToken,
        range: TextRange,
        how: How,
    ) -> Expr {
        if self.cx.components[ci].foreign.is_some() {
            return self.foreign_extend_call(ci, target, receiver, checked, n, range);
        }
        // A function at the top of a file has no `self` [D4].
        if self.cx.components[ci].is_free() {
            return self.call_of(target, checked, how, range);
        }
        put_first(&mut checked, receiver);
        self.call_of(target, checked, how, range)
    }

    /// [`Self::holder_call`] of a dependency's `extend` function: a call through the
    /// host, its receiver an entity or a type the engine keeps as one (`Motions`),
    /// which the call carries first [K2c; base-lib-4].
    #[inline(never)]
    fn foreign_extend_call(
        &mut self,
        ci: usize,
        target: Box<CallTarget>,
        receiver: Box<Expr>,
        args: Vec<Expr>,
        n: &SyntaxToken,
        range: TextRange,
    ) -> Expr {
        let module = self.cx.components[ci].foreign.clone().unwrap_or_default();
        let target = *target;
        let on_entity = matches!(receiver.ty, Ty::Entity)
            || matches!(receiver.ty, Ty::Host(h) if h.repr == crate::ty::Repr::Entity);
        let f = &self.cx.components[ci].fns[target.func];
        let why = if f.fails.is_some() {
            Some(
                "it can fail, and a failing `extend` function isn't called from another mod yet"
                    .to_string(),
            )
        } else if f.waits {
            Some(
                "it waits, and a waiting `extend` function isn't called from another mod yet"
                    .to_string(),
            )
        } else if on_entity
            || receiver.ty.is_error()
            || self.cx.prelude.extend_receiver_crosses(receiver.ty)
        {
            // A value other than an entity's goes as its bytes, first (X4 batch).
            self.cx.prelude.not_callable(f)
        } else {
            Some("it extends a value that can't cross between mods".to_string())
        };
        if let Some(why) = why {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0215",
                    n.range,
                    format!(
                        "`{}` is `{module}`'s, and another mod can't call it in this compiler: {why}",
                        n.text
                    ),
                )
            }));
        }
        Expr {
            kind: ExprKind::RemoteCall {
                entity: receiver,
                component: ci as u16,
                func: target.func,
                qualified: target.qualified,
                args,
                fails: target.fails,
                // A waiting `extend` function isn't called from another mod yet: the
                // check above refuses one.
                waits: None,
            },
            ty: target.ret,
            range,
        }
    }

    /// The function `n` of holder `ci` a call names, its `self` left out of its
    /// parameters.
    fn holder_target(
        &mut self,
        ci: usize,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Lookup {
        if call.is_none() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0212",
                    n.range,
                    format!("`{}` is a function: call it with `( )`", n.text),
                )
            }));
            return Lookup::Done(Box::new(error_expr(range)));
        }
        let comp = &self.cx.components[ci];
        let Some((fi, f)) = comp.func(&n.text) else {
            return Lookup::Done(Box::new(error_expr(range)));
        };
        if !f.public && ci != self.comp_index as usize && !comp.file.is_empty() {
            // Within a mod, a struct's functions are its own and its users' alike.
        }
        // A struct's or extended type's function takes its value first, as `self`,
        // which a call gives before its arguments; one at the top of a file takes
        // none [D4].
        let me = usize::from(!comp.is_free());
        Lookup::Found(Box::new(CallTarget {
            component: ci as u16,
            func: fi,
            qualified: f.qualified.clone(),
            fname: f.name.clone(),
            ret: f.ret,
            fails: f.fails,
            waits: false,
            params: f
                .params
                .iter()
                .skip(me)
                .map(|p| (p.label().to_string(), p.ty))
                .collect(),
            withs: f.params.iter().skip(me).map(|p| p.with.clone()).collect(),
            defaults: f
                .params
                .iter()
                .skip(me)
                .map(|p| p.default.clone())
                .collect(),
            rest: f.rest,
        }))
    }

    /// `Pull(toward: hit.point, speed: speed)`: a struct from its fields, each
    /// labelled; a value whose name is the field's is written once (`Pull(toward,
    /// speed)`), and a field with a default may be left out [A4].
    /// `Pull(toward: hit.point, speed: speed)`: a struct from its fields, each
    /// labelled; a value whose name is the field's is written once (`Pull(toward,
    /// speed)`), and a field with a default may be left out [A4].
    ///
    /// Only each field's value is checked here, where the checker goes a level
    /// deeper: which field an argument is, and the struct they make, are functions
    /// of their own (call K).
    fn struct_lit(
        &mut self,
        sig: &crate::prelude::StructSig,
        name: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        // A list, a trait's struct or a `ref` in it: only a data file gives one here.
        if sig.from_data_only() {
            for a in args {
                if let Some(v) = a.value() {
                    self.expr(v, None);
                }
            }
            let sname = sig.name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0433",
                    name.range,
                    format!("a `{sname}` comes from data in this compiler: code reads one, and can't write one"),
                )
                .help("it holds a list, a trait's struct or a `ref`, which only a data file fills")
            }));
            return error_expr(range);
        }
        let mut given: Vec<Option<Expr>> = Vec::new();
        given.resize_with(sig.shape().fields.len(), || None);
        // The fields in the order their values are written: the order they are
        // worked out in (call A).
        let mut written = Vec::new();
        // An argument that is no field's (reported): which fields are missing can't
        // be told from the rest.
        let mut stray = false;
        for a in args {
            match self.field_arg(sig, *a, &mut given) {
                FieldArg::Value(i, want, v) => {
                    let e = self.expr(v, Some(want));
                    self.field_value(sig, i, want, e, &mut given);
                    written.push(i);
                }
                // Still checked, for its own mistakes.
                FieldArg::Alone(v) => {
                    stray = true;
                    self.expr(v, None);
                }
                FieldArg::Skip => {}
            }
        }
        self.struct_of(sig, name, given, written, stray, range)
    }

    /// Which field of the struct the argument `a` is.
    fn field_arg<'a>(
        &mut self,
        sig: &crate::prelude::StructSig,
        a: ast::Arg<'a>,
        given: &mut [Option<Expr>],
    ) -> FieldArg<'a> {
        let shape = sig.shape();
        let (label, value) = (a.label(), a.value());
        let field = match (label, value.map(|v| v.kind())) {
            (Some(l), _) => Some((l.text.clone(), l.range)),
            (None, Some(AK::Name(t))) => Some((t.text.clone(), t.range)),
            _ => None,
        };
        let Some((fname, frange)) = field else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0430",
                    a.range(),
                    format!("each value of a `{}` says which field it is", sig.name),
                )
                .help(format!(
                    "write `field: value`; the fields are {}",
                    shape
                        .fields
                        .iter()
                        .map(|(f, _)| format!("`{f}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            }));
            return value.map_or(FieldArg::Skip, FieldArg::Alone);
        };
        let Some((i, want)) = shape.field(&fname) else {
            let mut d = Diagnostic::error(
                "P0431",
                frange,
                format!("`{}` has no field `{fname}`", sig.name),
            );
            if let Some(c) = closest(&fname, shape.fields.iter().map(|(f, _)| f.as_str())) {
                d = d.help(format!("did you mean `{c}`?"));
            }
            self.diags.push(d);
            return value.map_or(FieldArg::Skip, FieldArg::Alone);
        };
        self.deprecated_member(&shape.name.clone(), &fname, frange);
        if given[i].is_some() {
            self.report(diag(|| {
                Diagnostic::error("P0432", frange, format!("`{fname}` is given twice"))
            }));
            return FieldArg::Skip;
        }
        let Some(v) = value else {
            given[i] = Some(error_expr(a.range()));
            return FieldArg::Skip;
        };
        FieldArg::Value(i, want, v)
    }

    /// A field's checked value, as the field's type.
    fn field_value(
        &mut self,
        sig: &crate::prelude::StructSig,
        i: usize,
        want: Ty,
        e: Expr,
        given: &mut [Option<Expr>],
    ) {
        let e = body_of(e, want);
        let fname = &sig.shape().fields[i].0;
        self.expect(&e, want, &format!("`{}`'s `{fname}`", sig.name));
        given[i] = Some(e);
    }

    /// The struct its given fields make, the others taking their defaults.
    fn struct_of(
        &mut self,
        sig: &crate::prelude::StructSig,
        name: &SyntaxToken,
        given: Vec<Option<Expr>>,
        mut order: Vec<usize>,
        stray: bool,
        range: TextRange,
    ) -> Expr {
        let shape = sig.shape();
        // Then the fields nothing is written for (their defaults are constants).
        for i in 0..given.len() {
            if !order.contains(&i) {
                order.push(i);
            }
        }
        let mut fields = Vec::new();
        for (i, slot) in given.into_iter().enumerate() {
            match slot {
                Some(e) => fields.push(e),
                None => match sig.defaults.get(i).cloned().flatten() {
                    // The default as a value of its own type, then as the field's (a
                    // default for a `T?` field is there).
                    Some(d) => {
                        let want = shape.fields[i].1;
                        let own = match d {
                            Const::None => want,
                            _ => want.inner().unwrap_or(want),
                        };
                        fields.push(self.coerce(const_expr(&d, own, range), want));
                    }
                    // Its default is a mistake, reported where it is written.
                    None if stray || sig.broken.get(i) == Some(&true) => {
                        fields.push(error_expr(range))
                    }
                    None => {
                        self.report(diag(|| {
                            Diagnostic::error(
                                "P0433",
                                name.range,
                                format!("this `{}` needs its `{}`", sig.name, shape.fields[i].0),
                            )
                        }));
                        fields.push(error_expr(range));
                    }
                },
            }
        }
        Expr {
            kind: ExprKind::StructLit { fields, order },
            ty: sig.ty,
            range,
        }
    }

    /// `.keep(velocity)`: a case of an enum whose cases carry values, with its
    /// values, the first bare and the rest labelled [A3].
    fn case_value(
        &mut self,
        ty: Ty,
        n: &SyntaxToken,
        args: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let Ty::Payload(p) = ty else {
            return error_expr(range);
        };
        let Some(case) = p.case(&n.text) else {
            let mut d = Diagnostic::error(
                "P0207",
                n.range,
                format!("`{}` has no case `{}`", p.name, n.text),
            );
            if let Some(c) = closest(&n.text, p.cases.iter().map(|(c, _)| c.as_str())) {
                d = d.help(format!("did you mean `{c}`?")).fix(
                    format!("change it to `{c}`"),
                    n.range,
                    c.to_string(),
                );
            }
            self.diags.push(d);
            return error_expr(range);
        };
        let fields = p.cases[case].1.clone();
        // What the case's values default to: `.failed` is `.failed(.other)` [H4].
        let defaults = self.cx.prelude.case_defaults(ty, case);
        let all_default = defaults.len() == fields.len() && defaults.iter().all(Option::is_some);
        let args = match args {
            Some(a) => self.args_with(&n.text, &fields, &defaults, a, range),
            None if fields.is_empty() => Vec::new(),
            None if all_default => fields
                .iter()
                .zip(&defaults)
                .filter_map(|((_, t), d)| d.as_ref().map(|d| const_expr(d, *t, n.range)))
                .collect(),
            None => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0434",
                        n.range,
                        format!(
                            "`.{}` carries {}: write `.{}(…)`",
                            n.text,
                            fields
                                .iter()
                                .map(|(f, _)| format!("`{f}`"))
                                .collect::<Vec<_>>()
                                .join(", "),
                            n.text
                        ),
                    )
                }));
                return error_expr(range);
            }
        };
        Expr {
            kind: ExprKind::CaseValue {
                case: case as u16,
                args,
            },
            ty,
            range,
        }
    }

    /// A host member with no target on this host: a warning now, a failed run when it
    /// is called.
    fn missing(&mut self, member: &crate::prelude::HostMember, at: TextRange) -> Option<String> {
        if member.target.is_some() && !member.pending {
            return None;
        }
        let reason = format!("`{}` isn't available on this host yet", member.name);
        self.report(diag(|| {
            Diagnostic::warning("P0905", at, format!("{reason}: calling it fails the run"))
                .help(member.doc.clone())
        }));
        Some(reason)
    }

    /// Whether the entity value `e` carries `component`, as far as the checker
    /// knows: what its `with` says (a parameter's, an `if let`'s, a pattern's),
    /// what a query for a component found or a spawn made, every player's body's
    /// components, the run's own component and needs, and through each of those
    /// what they need [C2]. `None` when nothing says what it carries: what a
    /// function gives, a struct's field, the host's own entities
    /// (`player.realm`, `world.carrier`); the engine refuses such a call at run
    /// time when the entity has no such component.
    fn carries(&self, e: &Expr, component: &str) -> Option<bool> {
        let has = |w: &String| w == component || self.needs_it(w, component, 0);
        if e.ty == Ty::Player && self.cx.assets.players_carry(component) {
            return Some(true);
        }
        let known = |carried: Vec<String>| match carried.is_empty() {
            true => None,
            false => Some(carried.iter().any(has)),
        };
        match &e.kind {
            // Never refused: what it doesn't need, it may still have.
            ExprKind::SelfEntity => {
                let own = &self.cx.components[self.comp_index as usize];
                has(&own.name).then_some(true)
            }
            ExprKind::Local(id) => {
                let mut id = *id;
                // A copy of a parameter is the parameter.
                while let Some((_, of)) = self.copies.iter().find(|(copy, _)| *copy == id) {
                    id = *of;
                }
                if let Some((_, with, _)) = self.withs.iter().find(|(x, _, _)| *x == id) {
                    return Some(with.iter().any(has));
                }
                match self.inits.get(id.0 as usize) {
                    Some(Some(init)) => known(self.carried(init)),
                    _ => None,
                }
            }
            _ => known(self.carried(e)),
        }
    }

    /// What value `e` is known to carry, by the names the mod holds components
    /// under: a local's `with` (a query's, a filter's, an `if let`'s, a
    /// parameter's), or what the expression itself found. Empty when nothing is
    /// known.
    fn carried_by(&self, e: &Expr) -> Vec<String> {
        match &e.kind {
            ExprKind::Local(id) => {
                let mut id = *id;
                // A copy of a parameter is the parameter.
                while let Some((_, of)) = self.copies.iter().find(|(copy, _)| *copy == id) {
                    id = *of;
                }
                if let Some((_, with, _)) = self.withs.iter().find(|(x, _, _)| *x == id) {
                    return with.clone();
                }
                match self.inits.get(id.0 as usize) {
                    Some(Some(init)) => self.carried(init),
                    _ => Vec::new(),
                }
            }
            _ => self.carried(e),
        }
    }

    /// The dependency's component `e.bare` is, where `e` is known to carry exactly
    /// one component of that name and it is held qualified (`beltworks.Conveyor`,
    /// two dependencies having a `Conveyor`): the qualification its query or `with`
    /// wrote carries to the value [X1; the owner's decision, 2026-12-04].
    fn carried_qualified(&self, e: &Expr, bare: &str) -> Option<usize> {
        let carried = self.carried_by(e);
        let mut of = self
            .cx
            .prelude
            .dep_components
            .iter()
            .filter(|(_, n, held)| n == bare && held != n && carried.contains(held));
        let (_, _, held) = of.next()?;
        if of.next().is_some() {
            return None;
        }
        self.cx
            .components
            .iter()
            .position(|c| c.is_attached() && c.name == *held)
    }

    /// `entity.Component` where the entity may lack it: an error at the parameter
    /// unless its type says `with Component`; at the value when it is no local
    /// with a `with` of its own, but what it carries is known (a query's) [C2].
    fn require_with(&mut self, receiver: &Expr, component: &str) {
        if self.carries(receiver, component) != Some(false) {
            return;
        }
        if !self.missing_with_at_local(receiver, component, None) {
            let words = format!("this might not have a {component}");
            self.missing_with_here(receiver.range, component, words);
        }
    }

    /// Each argument of a call of the mod's function carries what its parameter's
    /// `with` asks (`pay(p: Player with Purse)`), as `p.Purse` in the function
    /// takes it to.
    fn args_carry(&mut self, target: &CallTarget, args: &[Expr]) {
        let last = target.params.len().saturating_sub(1);
        for (i, ((pname, ty), with)) in target.params.iter().zip(&target.withs).enumerate() {
            if with.is_empty() || (target.rest && i == last) {
                continue;
            }
            if !matches!(ty, Ty::Entity | Ty::Player) {
                continue;
            }
            let Some(arg) = args.get(i) else { continue };
            if arg.ty == Ty::Error {
                continue;
            }
            for w in with {
                if self.carries(arg, w) != Some(false) {
                    continue;
                }
                let needs = format!("`{}`'s `{pname}` needs a {w}", target.fname);
                if !self.missing_with_at_local(arg, w, Some((arg.range, needs.clone()))) {
                    self.missing_with_here(
                        arg.range,
                        w,
                        format!("this might not have a {w}, which {needs}"),
                    );
                }
            }
        }
    }

    /// P0212 at the value itself, which no `with` of its own can narrow: narrow it
    /// first with `if let`.
    fn missing_with_here(&mut self, at: TextRange, component: &str, words: String) {
        if self
            .diags
            .iter()
            .any(|d| d.code == "P0212" && d.range == at)
        {
            return;
        }
        self.report(diag(|| {
            Diagnostic::error("P0212", at, words).help(format!(
                "Narrow it first: `if let x: Entity with {component} = … {{ … }}`, and use `x`."
            ))
        }));
    }

    /// When `value` is a local whose `with` could say it carries `component` (a
    /// parameter, an `if let`'s name, or a copy of one), P0212 at its declaration
    /// with the fix that adds the `with`, and `used` labelled where it was needed;
    /// whether it was one.
    fn missing_with_at_local(
        &mut self,
        value: &Expr,
        component: &str,
        used: Option<(TextRange, String)>,
    ) -> bool {
        let ExprKind::Local(mut id) = value.kind else {
            return false;
        };
        // A copy of a parameter is the parameter: its `with` is what counts, and
        // the error is at the parameter, where the `with` goes.
        while let Some((_, of)) = self.copies.iter().find(|(copy, _)| *copy == id) {
            id = *of;
        }
        let Some((_, _, at)) = self.withs.iter().find(|(x, _, _)| *x == id).cloned() else {
            return false;
        };
        let local = &self.locals[id.0 as usize];
        let (name, decl) = (local.name.clone(), local.range);
        if self
            .diags
            .iter()
            .any(|d| d.code == "P0212" && d.range == decl)
        {
            return true;
        }
        let labelled = |d: Diagnostic| match &used {
            Some((range, text)) => d.label(*range, text.clone()),
            None => d,
        };
        if self.let_bound.contains(&id) {
            let ty = local.ty;
            let typed = ty == Ty::Player;
            let words = noun_words(component);
            let written = if typed {
                format!(" with {component}")
            } else {
                format!(": {} with {component}", ty.name(&self.cx))
            };
            self.report(diag(|| {
                labelled(
                    Diagnostic::error(
                        "P0212",
                        decl,
                        format!(
                            "`{name}` might be a dropped item or an arrow, which can't take {words}."
                        ),
                    )
                    .help(format!(
                        "Add `{}` so this only runs for things that have {component}.",
                        written.trim_start()
                    ))
                    .fix(
                        format!("Add {}", written.trim_start()),
                        TextRange::empty(at),
                        written,
                    ),
                )
            }));
            return true;
        }
        self.report(diag(|| {
            labelled(
                Diagnostic::error(
                    "P0212",
                    decl,
                    format!("`{name}` might not have a {component}."),
                )
                .help(format!(
                    "Add `with {component}` so this only runs for players carrying one."
                ))
                .fix(
                    format!("Add with {component}"),
                    TextRange::empty(at),
                    format!(" with {component}"),
                ),
            )
        }));
        true
    }

    /// A function of a component on another entity: `player.CoinPurse.earn(1)`.
    fn remote_call(
        &mut self,
        receiver: Box<Expr>,
        ci: u16,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        // Client code reads a synced var or a setting of a component on another
        // entity, or on its world's, realm's or experience's carrier, as this
        // machine holds it [D3].
        if call.is_none() && self.component.client.is_some() {
            return self.remote_read(receiver, ci, n, range);
        }
        // A var of the component, read: a call of the function made to read it
        // ([`crate::items::remote_reads`]) [C3].
        if call.is_none() {
            let comp = &self.cx.components[ci as usize];
            if let Some((fi, f)) = comp
                .func(&crate::items::getter_name(&n.text))
                .filter(|(_, f)| f.getter.is_some())
            {
                return Expr {
                    kind: ExprKind::RemoteCall {
                        entity: receiver,
                        component: ci,
                        func: fi,
                        qualified: f.qualified.clone(),
                        args: Vec::new(),
                        fails: None,
                        waits: None,
                    },
                    ty: f.ret,
                    range,
                };
            }
        }
        // A dependency's function that waits, started: `start` makes it a task of
        // this mod's (`remote_starts`) [lists-seams S4].
        let x = self.component_call(ci, n, call, range, how);
        let ExprKind::Call {
            component,
            func,
            qualified,
            args,
            fails,
            waits,
        } = x.kind
        else {
            return x;
        };
        // A function that waits, on another entity: the caller waits with it as one
        // task. A dependency's goes through the host (`call-waiting`) [X4, M3;
        // crossmod-1 W]; the mod's own starts its task in the module and waits on
        // its key [M3; patina-1.0.md 166].
        let callee = &self.cx.components[ci as usize].fns[func];
        // An `internal fn` is its mod's components' to call, as a `pub fn` is.
        if !callee.public && !callee.internal {
            let c = self.cx.components[ci as usize].name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0214",
                    n.range,
                    format!("`{}` is private to `{c}`", n.text),
                )
            }));
        }
        // A dependency's: called through the host, which carries only what crosses
        // [X4; rung 13].
        if let Some(module) = self.cx.components[ci as usize].foreign.clone()
            && let Some(why) = self
                .cx
                .prelude
                .not_callable(&self.cx.components[ci as usize].fns[func])
        {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0215",
                    n.range,
                    format!(
                        "`{}` is `{module}`'s, and another mod can't call it in this compiler: {why}",
                        n.text
                    ),
                )
            }));
        }
        // One its mod marks `deprecated("…")`: it works, and goes in the mod's next
        // major version [X6; crossmod-1 I].
        if let Some(module) = self.cx.components[ci as usize].foreign.clone() {
            let c = self.cx.components[ci as usize].name.clone();
            if let Some(why) = self.cx.prelude.deprecated.get(&format!("{c}.{}", n.text)) {
                let why = why.clone();
                self.report(diag(|| deprecated_use(n.range, &n.text, &module, &why)));
            }
        }
        Expr {
            kind: ExprKind::RemoteCall {
                entity: receiver,
                component,
                func,
                qualified,
                args,
                fails,
                waits,
            },
            ty: x.ty,
            range,
        }
    }

    /// An op on an amount: `balance.merge(coins)`, `balance.split(n)`,
    /// `coins.burn(reason: …)`, `coins.value` [O7].
    fn amount_op(
        &mut self,
        receiver: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        // A stack has `split` and `merge`, whose count is its items [A6].
        let am = match receiver.ty {
            Ty::Amount(am) => Some(am),
            t if t.is_stack() => None,
            _ => return error_expr(range),
        };
        let units = match am {
            Some(am) => self.cx.amounts[am as usize].to_lowercase(),
            None => "items".to_string(),
        };
        if am.is_none()
            && let ExprKind::Var(_) = receiver.kind
        {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0206",
                    n.range,
                    format!("a stack kept in a var can't `{}` where it is kept", n.text),
                )
                .help("take it out of the var first (`let s = stack ?? return`), then split or merge it")
            }));
            return error_expr(range);
        }
        let amount_err = self.cx.prelude.host_ty("AmountError");
        let (op, params, ty, fails): (AmountOp, Vec<(String, Ty)>, Ty, Option<Ty>) =
            match (n.text.as_str(), call.is_some()) {
                ("merge", true) => (
                    AmountOp::Merge,
                    vec![("other".into(), receiver.ty)],
                    Ty::Unit,
                    None,
                ),
                ("split", true) => (
                    AmountOp::Split,
                    vec![("count".into(), Ty::Int)],
                    receiver.ty,
                    amount_err,
                ),
                ("burn", true) => (
                    AmountOp::Burn,
                    vec![("reason".into(), Ty::Str)],
                    Ty::Unit,
                    None,
                ),
                ("value", false) if am.is_some() => (AmountOp::Value, vec![], Ty::Int, None),
                _ => {
                    let name = am.map_or("an ItemStack".to_string(), |am| {
                        self.cx.amounts[am as usize].clone()
                    });
                    self.report(diag(|| {
                        Diagnostic::error("P0206", n.range, format!("{name} has no `{}`", n.text))
                            .help("an amount can `merge`, `split`, `burn` and read its `value`")
                    }));
                    return error_expr(range);
                }
            };
        // `burn`'s reason is labelled: its first argument is the reason.
        let params: Vec<(String, Ty)> = params;
        let args = match call {
            Some(a) if op == AmountOp::Burn => {
                // `burn(reason: "…")`: one labelled argument.
                let mut out = Vec::new();
                for arg in a {
                    if let Some(v) = arg.value() {
                        let e = self.expr(v, Some(Ty::Str));
                        self.expect(&e, Ty::Str, "`burn`'s reason");
                        out.push(e);
                    }
                }
                out
            }
            Some(a) => {
                let before = self.counting.take();
                if op == AmountOp::Split {
                    self.counting = a
                        .first()
                        .and_then(|x| x.value())
                        .map(|v| (v.range(), units.clone(), true));
                }
                let out = self.args(&n.text, &params, a, range);
                self.counting = before;
                out
            }
            None => Vec::new(),
        };
        let kind = match receiver.kind {
            ExprKind::Var(var) => ExprKind::AmountVar {
                op,
                var,
                name: self.component.vars[var].name.clone(),
                args,
            },
            _ => {
                if op == AmountOp::Burn || op == AmountOp::Merge {
                    // `into.merge(other)` keeps `into`; `x.burn()` spends `x`.
                }
                ExprKind::AmountHeld {
                    op,
                    target: receiver,
                    args,
                }
            }
        };
        let e = Expr { kind, ty, range };
        let _ = fails;
        if !how.handled {
            self.unhandled(&e, &n.text);
        }
        e
    }

    /// `x.Component.var = …` or `+=`: another component's state [C3], and an
    /// amount, which is never added to [O7].
    fn foreign_assign(
        &mut self,
        place: ast::Expr<'_>,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Option<Option<Stmt>> {
        let AK::Field {
            base: Some(base),
            name: Some(var),
        } = place.kind()
        else {
            return None;
        };
        // `other.Conveyor.load`, or `belt.load` of a needed component.
        let (ci, owner_text) = match base.kind() {
            AK::Field {
                base: Some(owner),
                name: Some(comp_name),
            } => {
                let ci = self.component_named(&comp_name.text)?;
                let on = format!("{}.{}", node_text(owner), self.cx.components[ci].name);
                (ci, on)
            }
            // Client code's own word for that is P0850 (`place`).
            AK::Name(t) if self.lookup(&t.text).is_none() && self.component.client.is_none() => {
                let (_, need) = self.component.need(&t.text)?;
                (self.component_named(&need.component)?, t.text.clone())
            }
            _ => return None,
        };
        let comp = &self.cx.components[ci];
        let value_text = value.map(node_text).unwrap_or_default();
        let (_, v) = comp.var(&var.text)?;
        // Another mod's `pub var` is read, and changed only by its own mod [X4].
        if let Some(module) = comp.foreign.clone()
            && v.public
            && !matches!(v.ty, Ty::Amount(_))
        {
            let c = comp.name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0213",
                    var.range,
                    format!(
                        "`{}` is `{module}`'s: another mod reads a `pub var`, and only its own mod changes it",
                        var.text
                    ),
                )
                .help(format!("call one of `{c}`'s functions that changes it"))
            }));
            if let Some(v) = value {
                self.expr(v, None);
            }
            return Some(None);
        }
        let mut d = match v.ty {
            Ty::Amount(am) => {
                let coins = self.cx.amounts[am as usize].to_ascii_lowercase();
                Diagnostic::error(
                    "P0213",
                    var.range,
                    format!(
                        "Only {} can change `{}`, and {coins} can only be minted or merged, never added to.",
                        comp.name, var.text
                    ),
                )
            }
            _ => Diagnostic::error(
                "P0213",
                var.range,
                format!(
                    "Only {} can change `{}`: call one of its functions.",
                    comp.name, var.text
                ),
            ),
        };
        // The function that mints this amount, with the value as its first argument.
        if let Ty::Amount(am) = v.ty
            && let Some(f) = comp.fns.iter().find(|f| {
                f.public && f.mints.as_deref() == Some(self.cx.amounts[am as usize].as_str())
            })
        {
            let rest: String = f
                .params
                .iter()
                .skip(1)
                .map(|p| format!(", {}: \"…\"", p.name))
                .collect();
            let call = format!("{owner_text}.{}({value_text}{rest})", f.name);
            d = d
                .help(format!(
                    "Call `{call}`: it mints the {} with a reason for the economy report.",
                    self.cx.amounts[am as usize].to_ascii_lowercase()
                ))
                .fix(format!("Use {}", f.name), range, call);
        }
        self.diags.push(d);
        // The value is still checked, for its own mistakes.
        if let Some(v) = value {
            self.expr(v, None);
        }
        Some(None)
    }

    /// `need.f(…)`, or the component's own `f(…)`. Only the arguments are checked
    /// here, since that is where the checker goes a level deeper: finding the
    /// function and making the call of it are functions of their own (call K).
    fn component_call(
        &mut self,
        ci: u16,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let target = match self.call_target(ci, n, call, range) {
            Lookup::Found(t) => t,
            Lookup::Done(e) => return *e,
            Lookup::Unknown => {
                self.args_alone(call);
                return error_expr(range);
            }
        };
        // Called from here, not from a function between: this is a level of every
        // nested call (call K).
        let checked = if target.rest {
            self.args_rest(&target, call.unwrap_or_default(), range)
        } else {
            self.args_with(
                &target.fname,
                &target.params,
                &target.defaults,
                call.unwrap_or_default(),
                range,
            )
        };
        self.whole_numbers = None;
        self.args_carry(&target, &checked);
        self.call_of(target, checked, how, range)
    }

    /// `other.Part.reach` in client code [D3]: a `sync` or `sync(owner)` var, or a
    /// setting, of component `ci` on the entity `receiver`. A var only the server
    /// has is refused (P0856); a name that is neither is P0854: client code calls
    /// no other entity's function.
    #[inline(never)]
    fn remote_read(
        &mut self,
        receiver: Box<Expr>,
        ci: u16,
        n: &SyntaxToken,
        range: TextRange,
    ) -> Expr {
        let comp = &self.cx.components[ci as usize];
        if comp.foreign.is_some() {
            let c = comp.name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0909",
                    n.range,
                    format!("client code reading another mod's `{c}` isn't built in this compiler yet"),
                )
                .help("read your own mod's components, or ask the other mod for a synced copy on one of yours")
            }));
            return error_expr(range);
        }
        let (member, ty, setting) = if let Some((i, v)) = comp.var(&n.text) {
            if v.audience == crate::items::Audience::Server {
                let c = comp.name.clone();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0856",
                        n.range,
                        format!("`{}` is the server's: client code can't read it", n.text),
                    )
                    .help(format!(
                        "client code reads what every machine that sees the entity has: make it `sync var {}` in `{c}`",
                        n.text
                    ))
                }));
                return error_expr(range);
            }
            (i, v.ty, false)
        } else if let Some((i, s)) = comp.setting(&n.text) {
            (i, s.ty, true)
        } else {
            let c = comp.name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0854",
                    n.range,
                    format!(
                        "client code reads `{c}`'s synced vars and settings on another entity, and calls none of its functions"
                    ),
                )
            }));
            return error_expr(range);
        };
        Expr {
            kind: ExprKind::RemoteRead {
                entity: receiver,
                component: ci,
                member,
                setting,
            },
            ty,
            range,
        }
    }

    /// The function `n` of component `ci` a call names, or why there is none.
    fn call_target(
        &mut self,
        ci: u16,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Lookup {
        let comp = &self.cx.components[ci as usize];
        // Client code reads the synced vars of what it needs [P6]: a `sync` var, which
        // every machine that sees the entity has, and a `sync(owner)` one, which only
        // its owner's machine has: read anywhere else, it ends that entity's run (the
        // owner's rule, 2026-11-24). A var only the server has is refused (rung 14).
        if call.is_none()
            && self.component.client.is_some()
            && let Some((var, v)) = comp.var(&n.text)
        {
            match v.audience {
                crate::items::Audience::Public | crate::items::Audience::Owner => {
                    return Lookup::Done(Box::new(Expr {
                        kind: ExprKind::NeedVar { component: ci, var },
                        ty: v.ty,
                        range,
                    }));
                }
                // Only the players with a screen open on it have it [C4], and only
                // those who share the team its kind names [M6]: client code reads
                // what every machine that sees the entity has, or its owner's.
                crate::items::Audience::Viewers | crate::items::Audience::Team(_) => {
                    let who = if v.audience == crate::items::Audience::Viewers {
                        "the players with a screen open on it"
                    } else {
                        "the players who share its team"
                    };
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0856",
                            n.range,
                            format!("`{}` is shown to {who}: client code can't read it", n.text),
                        )
                        .help(format!(
                            "client code reads a `sync var` or a `sync(owner) var`; a screen shows `{}` to {who}",
                            n.text
                        ))
                    }));
                }
                crate::items::Audience::Server => {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0856",
                            n.range,
                            format!("`{}` is the server's: client code can't read it", n.text),
                        )
                        .help(format!(
                            "client code reads what every machine that sees the entity has: make it `sync var {}` in `{}`",
                            n.text, comp.name
                        ))
                    }));
                }
            }
            return Lookup::Done(Box::new(error_expr(range)));
        }
        // And its settings [D2]: what data says the component is, the same on every
        // machine, so its settings part goes wherever the entity is seen.
        if call.is_none()
            && self.component.client.is_some()
            && let Some((setting, s)) = comp.setting(&n.text)
        {
            return Lookup::Done(Box::new(Expr {
                kind: ExprKind::NeedSetting {
                    component: ci,
                    setting,
                },
                ty: s.ty,
                range,
            }));
        }
        // C3 lets any code read a var, and a setting: a needed component's is read
        // through the function made to read it ([`crate::items::remote_reads`]). A
        // dependency's setting is read only when it is `pub let` [X4].
        if call.is_none()
            && let Some((func, f)) = comp
                .func(&crate::items::getter_name(&n.text))
                .filter(|(_, f)| f.getter.is_some())
        {
            return Lookup::Done(Box::new(Expr {
                kind: ExprKind::Call {
                    component: ci,
                    func,
                    qualified: f.qualified.clone(),
                    args: Vec::new(),
                    fails: None,
                    waits: None,
                },
                ty: f.ret,
                range,
            }));
        }
        if call.is_none()
            && let Some(module) = comp.foreign.clone()
            && comp.setting(&n.text).is_some()
        {
            let c = comp.name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0231",
                    n.range,
                    format!(
                        "`{}` is a setting of `{module}`'s `{c}` that isn't `pub`: another mod reads only its `pub let`s",
                        n.text
                    ),
                )
                .help(format!(
                    "ask `{module}` to make it `pub let {}`, or for a `pub fn` that gives it",
                    n.text
                ))
            }));
            return Lookup::Done(Box::new(error_expr(range)));
        }
        if call.is_none() && (comp.var(&n.text).is_some() || comp.setting(&n.text).is_some()) {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0909",
                    n.range,
                    "reading another component's var isn't built in this compiler yet",
                )
                .help(format!(
                    "give `{}` a function that returns `{}`, and call that",
                    comp.name, n.text
                ))
            }));
            return Lookup::Done(Box::new(error_expr(range)));
        }
        if call.is_none() {
            self.report(diag(|| Diagnostic::error(
                "P0213",
                n.range,
                format!(
                    "another component's state is changed only through its functions: call one of `{}`'s",
                    comp.name
                ),
            )));
            return Lookup::Done(Box::new(error_expr(range)));
        }
        // A dependency's `internal fn`: its own mod's components call it, no other
        // mod does, and the engine refuses one that tries.
        if let Some(module) = &comp.foreign
            && comp.internal_fns.contains(&n.text)
        {
            let (c, module) = (comp.name.clone(), module.clone());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0230",
                    n.range,
                    format!(
                        "`{c}.{}` is internal to `{module}`: only its own mod's components call it",
                        n.text
                    ),
                )
                .help(format!(
                    "ask `{module}` for a `pub fn` that does what you need"
                ))
            }));
            return Lookup::Done(Box::new(error_expr(range)));
        }
        let Some((fi, f)) = comp.func(&n.text) else {
            let known = comp
                .fns
                .iter()
                .filter(|f| f.public)
                .map(|f| f.name.as_str());
            let mut d = Diagnostic::error(
                "P0206",
                n.range,
                format!("`{}` has no function named `{}`.", comp.name, n.text),
            );
            if let Some(c) = closest(&n.text, known) {
                d = d.help(format!("Did you mean `{c}`?")).fix(
                    format!("Use {c}"),
                    n.range,
                    c.to_string(),
                );
            }
            self.diags.push(d);
            return Lookup::Unknown;
        };
        // An `internal fn` is its mod's components' to call, as a `pub fn` is.
        if !f.public && !f.internal && ci != self.comp_index {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0214",
                    n.range,
                    format!("`{}` is private to `{}`", n.text, comp.name),
                )
                .label_in(&comp.file, f.name_range, "declared here")
                .help("mark it `pub fn` so other components can call it, or `internal fn` so only this mod's can")
            }));
        }
        self.whole_numbers = f.mints.as_ref().map(|m| format!("{m} are whole numbers."));
        Lookup::Found(Box::new(CallTarget {
            component: ci,
            func: fi,
            qualified: f.qualified.clone(),
            fname: f.name.clone(),
            ret: f.ret,
            fails: f.fails,
            waits: f.waits,
            params: f
                .params
                .iter()
                .map(|p| (p.label().to_string(), p.ty))
                .collect(),
            withs: f.params.iter().map(|p| p.with.clone()).collect(),
            defaults: f.params.iter().map(|p| p.default.clone()).collect(),
            rest: f.rest,
        }))
    }

    /// The arguments of a call of a mod's function whose last parameter takes any
    /// number of values: the others as [`Self::args_with`] checks them, then the
    /// values from its place on, each bare, as the list it sees [C12].
    #[inline(never)]
    fn args_rest(
        &mut self,
        target: &CallTarget,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Vec<Expr> {
        let Some((last, fixed)) = target.params.split_last() else {
            return self.args_with(&target.fname, &target.params, &[], args, range);
        };
        let item = last.1.item().unwrap_or(Ty::Error);
        let (head, tail) = args.split_at(fixed.len().min(args.len()));
        let mut checked = self.args_with(&target.fname, fixed, &[], head, range);
        let mut items = Vec::with_capacity(tail.len());
        for a in tail {
            if let Some(l) = a.label() {
                let (fname, pname) = (target.fname.clone(), last.0.clone());
                let at = TextRange::new(
                    l.range.start,
                    a.value().map_or(l.range.end, |v| v.range().start),
                );
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0320",
                        l.range,
                        format!("`{fname}` takes any number of `{pname}`, given bare: no label"),
                    )
                    .fix("Take the label out", at, String::new())
                }));
            }
            let Some(v) = a.value() else { continue };
            let e = self.expr(v, Some(item));
            let e = self.coerce(e, item);
            self.expect(
                &e,
                item,
                &format!("each of `{}`'s `{}`", target.fname, last.0),
            );
            items.push(e);
        }
        checked.push(Expr {
            kind: ExprKind::ListOf(items),
            ty: last.1,
            range,
        });
        checked
    }

    /// The call of `target` with its checked arguments.
    fn call_of(
        &mut self,
        target: Box<CallTarget>,
        checked: Vec<Expr>,
        how: How,
        range: TextRange,
    ) -> Expr {
        let t = *target;
        // A struct passed where the mod's own function takes a trait is named as the
        // mod declares it: the function's trait calls dispatch on that name
        // [X3; lang-core-4].
        let mut checked = checked;
        for a in &mut checked {
            if let ExprKind::ToTrait { value, name } = &mut a.kind
                && let Ty::Struct(s) = value.ty
            {
                *name = s.name.clone();
            }
        }
        let site = if t.waits && !how.started {
            self.may_wait(range, &format!("`{}` waits", t.fname));
            Some(format!("{}()", t.qualified))
        } else {
            None
        };
        let mut e = Expr {
            kind: ExprKind::Call {
                component: t.component,
                func: t.func,
                qualified: t.qualified,
                args: checked,
                fails: t.fails,
                waits: site,
            },
            ty: t.ret,
            range,
        };
        // Given a struct for each trait parameter, a generic function's call is a
        // call of its copy for those structs [X3; generics per type].
        crate::instances::instantiate_call(self.cx.components, &mut e);
        // A started call's failure is `start`'s to refuse (P0812): it has nowhere
        // to go, so no handling would help.
        if !how.handled && !how.started {
            self.unhandled(&e, &t.fname);
        }
        e
    }

    /// Check the arguments of a call whose function is unknown (already reported),
    /// for their own mistakes.
    fn args_alone(&mut self, args: Option<&[ast::Arg<'_>]>) {
        for a in args.unwrap_or_default() {
            if let Some(v) = a.value() {
                self.expr(v, None);
            }
        }
    }

    /// Check a call's arguments against parameters `params`: the first bare, the rest
    /// labelled with their names [C12].
    fn args(
        &mut self,
        fname: &str,
        params: &[(String, Ty)],
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Vec<Expr> {
        self.args_with(fname, params, &[], args, range)
    }

    /// [`Self::args`], with each parameter's default for when it is left out.
    fn args_with(
        &mut self,
        fname: &str,
        params: &[(String, Ty)],
        defaults: &[Option<Const>],
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Vec<Expr> {
        // Out of order (reported): each value is checked for itself, since which
        // parameter it is for is what is unclear.
        if self.out_of_order(fname, params, args) {
            self.args_alone(Some(args));
            return params.iter().map(|_| error_expr(range)).collect();
        }
        let (bound, extra) = self.bind_args(fname, params, args);
        let mut checked = Vec::with_capacity(params.len());
        for (i, (pname, want)) in params.iter().enumerate() {
            let arg = bound[i].map(|k| args[k]);
            self.arg(fname, i, pname, *want, defaults, arg, range, &mut checked);
        }
        if !extra.is_empty() {
            self.extra_args(fname, params.len(), &extra);
        }
        checked
    }

    /// Which argument each parameter is given [C12]: a labelled one by its label (the
    /// first, written bare, by its place), so one with a default may be left
    /// out before a later one is given (`P(a: 1, c: 5)`), and one with no label by
    /// its place (P0315 says it wants one). A label no parameter has is P0316: at a
    /// place no other argument takes, it is that parameter's (and the error says
    /// so); elsewhere it names the closest. What no parameter takes is given back,
    /// in the order written.
    fn bind_args<'a>(
        &mut self,
        fname: &str,
        params: &[(String, Ty)],
        args: &[ast::Arg<'a>],
    ) -> (Vec<Option<usize>>, Vec<ast::Arg<'a>>) {
        let mut bound: Vec<Option<usize>> = vec![None; params.len()];
        let mut extra = Vec::new();
        let mut unknown = Vec::new();
        for (k, a) in args.iter().enumerate() {
            // The first argument binds by its label too, when it names a parameter:
            // `reset(to: 3)` leaves out `hard`, which has a default [D61.5]. Under a
            // label no parameter has, it is the first parameter's (P0314 says so).
            let at = match a.label() {
                Some(l) => match params.iter().position(|(p, _)| *p == l.text) {
                    Some(at) => at,
                    None if k == 0 => 0,
                    None => {
                        unknown.push(k);
                        continue;
                    }
                },
                None => k,
            };
            match bound.get_mut(at) {
                Some(slot @ None) => *slot = Some(k),
                _ => extra.push(*a),
            }
        }
        for k in unknown {
            let Some(l) = args[k].label() else { continue };
            let (fname, l) = (fname.to_string(), l.clone());
            match bound.get_mut(k) {
                // Where it stands, it is that parameter's, whose name it misspells:
                // [`Self::arg_value`] says so.
                Some(slot @ None) => *slot = Some(k),
                _ => {
                    let near = closest(&l.text, params.iter().map(|(p, _)| p.as_str()))
                        .map(str::to_string);
                    self.report(diag(|| {
                        let d = Diagnostic::error(
                            "P0316",
                            l.range,
                            format!("`{fname}` has no `{}:`", l.text),
                        );
                        match near {
                            Some(c) => d.help(format!("did you mean `{c}:`?")),
                            None => d,
                        }
                    }));
                    self.args_alone(Some(std::slice::from_ref(&args[k])));
                }
            }
        }
        (bound, extra)
    }

    /// Whether the labels of a call name the function's parameters in another order
    /// than it declares them: one error, at the first label that comes too late.
    fn out_of_order(
        &mut self,
        fname: &str,
        params: &[(String, Ty)],
        args: &[ast::Arg<'_>],
    ) -> bool {
        let mut last: Option<(usize, &SyntaxToken)> = None;
        for a in args.iter() {
            let Some(l) = a.label() else { continue };
            let Some(at) = params.iter().position(|(p, _)| *p == l.text) else {
                continue;
            };
            match last {
                Some((before, later)) if at < before => {
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0316",
                            l.range,
                            format!(
                                "`{}:` goes before `{}:`: arguments are written in the order `{fname}` declares them",
                                l.text, later.text
                            ),
                        )
                    }));
                    return true;
                }
                _ => last = Some((at, l)),
            }
        }
        false
    }

    /// The arguments past the last parameter: each is an error.
    fn extra_args(&mut self, fname: &str, takes: usize, extra: &[ast::Arg<'_>]) {
        for extra in extra {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0318",
                    extra.range(),
                    format!("`{fname}` takes {takes} argument(s)"),
                )
            }));
        }
    }

    /// One argument of a call: argument `i`, for the parameter `pname` of type `want`
    /// (see [`Self::args_with`]). Only the value is checked here, where the checker
    /// goes a level deeper; its label before and its fit after are functions of their
    /// own (call K).
    #[allow(clippy::too_many_arguments)]
    fn arg(
        &mut self,
        fname: &str,
        i: usize,
        pname: &str,
        want: Ty,
        defaults: &[Option<Const>],
        arg: Option<ast::Arg<'_>>,
        range: TextRange,
        out: &mut Vec<Expr>,
    ) {
        let Some(v) = self.arg_value(fname, i, pname, want, defaults, arg, range, out) else {
            return;
        };
        // A trait takes any struct offering it, as itself (the call is made for its
        // type) [X3]: the value is checked with no type wanted of it.
        let offered = matches!(want, Ty::Trait(_));
        let e = Box::new(self.expr(v, Some(want).filter(|_| !offered)));
        // Nothing more is held here: this is a level of every nested call (call K).
        match want {
            Ty::Trait(t) => self.trait_arg(e, t, want, (fname, pname, v), out),
            _ => self.arg_fits(e, want, fname, pname, out, v),
        }
    }

    /// What is written for argument `i`, its label checked. When nothing is, or what
    /// is written is already known to be a mistake, what stands for it goes to `out`.
    #[allow(clippy::too_many_arguments)]
    fn arg_value<'a>(
        &mut self,
        fname: &str,
        i: usize,
        pname: &str,
        want: Ty,
        defaults: &[Option<Const>],
        arg: Option<ast::Arg<'a>>,
        range: TextRange,
        out: &mut Vec<Expr>,
    ) -> Option<ast::Expr<'a>> {
        let Some(arg) = arg else {
            if let Some(d) = defaults.get(i).cloned().flatten() {
                {
                    out.push(const_expr(&d, want, range));
                    return None;
                }
            }
            self.report(diag(|| {
                Diagnostic::error(
                    "P0313",
                    TextRange::empty(range.end.saturating_sub(1)),
                    format!("`{fname}` needs its `{pname}`"),
                )
            }));
            {
                out.push(error_expr(range));
                return None;
            }
        };
        match (i, arg.label()) {
            // The first argument may say its parameter's name when that reads
            // better (`trace(within: 20m)`) [decided under the owner's
            // delegation, 2026-11-11]; any other label is a mistake.
            (0, Some(l)) if l.text == *pname => {}
            (0, Some(l)) => self.report(diag(|| {
                Diagnostic::error("P0314", l.range, "the first argument has no label")
                    .help("functions are named so their first argument is obvious")
            })),
            (i, None) if i > 0 => {
                let text = arg.value().map(node_text).unwrap_or_default();
                self.report(diag(|| {
                    Diagnostic::error("P0315", arg.range(), "This argument needs its label.")
                        .help(format!(
                            "Only the first argument goes without a label. Write `{pname}: {text}`."
                        ))
                        .fix(
                            format!("Add {pname}:"),
                            TextRange::empty(arg.range().start),
                            format!("{pname}: "),
                        )
                }))
            }
            (_, Some(l)) if i > 0 && l.text != *pname => self.report(diag(|| {
                Diagnostic::error(
                    "P0316",
                    l.range,
                    format!(
                        "`{fname}` has no `{}:`; this argument is `{pname}:`",
                        l.text
                    ),
                )
            })),
            _ => {}
        }
        let Some(v) = arg.value() else {
            {
                out.push(error_expr(arg.range()));
                return None;
            }
        };
        // An enum argument whose case doesn't exist: say what it takes.
        if let (Ty::Enum(en), AK::DotCase(Some(case))) = (want, v.kind())
            && !self.cx.prelude.enums[en as usize]
                .cases
                .contains(&case.text)
        {
            let def = defaults.get(i).cloned().flatten();
            self.unknown_case_arg(en, case, pname, def);
            {
                out.push(error_expr(v.range()));
                return None;
            }
        }
        Some(v)
    }

    /// A struct passed where the trait `t` is wanted: the function, the parameter,
    /// and the argument as written.
    fn trait_arg(
        &mut self,
        e: Box<Expr>,
        t: u16,
        want: Ty,
        (fname, pname, v): (&str, &str, ast::Expr<'_>),
        out: &mut Vec<Expr>,
    ) {
        // A value of the trait itself (a generic function's parameter) is passed on
        // as it is: the mod's own function called is generic too, and a copy passes
        // it the struct [X3; generics per type]. The host takes only a struct
        // ([`Self::host_call_of`]).
        if e.ty == Ty::Trait(t) {
            return out.push(*e);
        }
        // A unique struct isn't held as a trait: a trait parameter takes nothing to
        // hand on, so the struct would vanish in the function (each copy of it reads
        // its parameter), or be copied as a trait value's bytes [A6, X3; unique into
        // generics].
        if e.ty.is_unique()
            && let Ty::Struct(s) = e.ty
            && self.cx.prelude.offers(e.ty, t)
        {
            let tn = self.cx.prelude.trait_name(t);
            let sn = s.name.clone();
            let written = v.0.text().trim().to_string();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0729",
                    e.range,
                    format!(
                        "`{written}` is unique, and `{fname}`'s `{pname}` is a `{tn}`: a trait parameter takes no value to hand on"
                    ),
                )
                .help(format!(
                    "call what you need on `{written}` itself, or give `{fname}` a `{sn}` parameter, which takes it and hands it on"
                ))
            }));
            return out.push(error_expr(e.range));
        }
        if !e.ty.is_error() && !self.cx.prelude.offers(e.ty, t) {
            let tn = self.cx.prelude.trait_name(t);
            let what = self.a(e.ty);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0423",
                    e.range,
                    format!("`{fname}`'s `{pname}` is a `{tn}`, but {what} doesn't offer it"),
                )
                .help(format!(
                    "pass a struct that offers `{tn}`: `struct Name: {} {{ … }}`",
                    crate::diag::as_code(&tn)
                ))
            }));
            return out.push(error_expr(e.range));
        }
        let range = e.range;
        // The host keys a struct it is given by the mod that declares it: a motion
        // kind is `<mod>:<struct_in_snake>`, so a game starting a dependency's
        // struct starts the dependency's kind (`base-player:dash`), not one of its
        // own (K1c; the owner's decisions, 2026-12-04). A call to the mod's own
        // function names the struct as the mod declares it, below [X3].
        // (Checked with no mod, as the IR's own tests are, it is the bare name.)
        let name = match e.ty {
            Ty::Struct(s) => {
                let bare = crate::prelude::HostPrelude::bare(&s.name);
                match self.cx.prelude.mod_of(&s.name) {
                    "" => crate::items::snake(bare),
                    m => format!("{m}:{}", crate::items::snake(bare)),
                }
            }
            _ => String::new(),
        };
        out.push(Expr {
            kind: ExprKind::ToTrait { value: e, name },
            ty: want,
            range,
        });
    }

    /// A checked argument as the parameter's type.
    fn arg_fits(
        &mut self,
        e: Box<Expr>,
        want: Ty,
        fname: &str,
        pname: &str,
        out: &mut Vec<Expr>,
        written: ast::Expr<'_>,
    ) {
        let e = body_of(*e, want);
        // A count with decimals given to an amount [a2]: said at what brings them.
        if want == Ty::Int
            && e.ty == Ty::Float
            && self.blame_setting(&e).is_none()
            && let Some((at, units, splits)) = self.counting.clone()
            && at == written.range()
        {
            self.decimals(&e, written, &units, splits);
            return out.push(e);
        }
        // A setting with decimals passed where an int is wanted: the mistake is
        // the setting's default [B8].
        if want == Ty::Int
            && e.ty == Ty::Float
            && let Some(i) = self.blame_setting(&e)
        {
            let s = &self.component.settings[i];
            let whole = s.init.as_f64().map_or(1.0, |x| x.round().max(1.0));
            let fixed = format!("{whole}");
            let lead = self
                .whole_numbers
                .clone()
                .unwrap_or_else(|| format!("`{fname}` takes whole numbers."));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0325",
                    s.init_range,
                    format!(
                        "`{}` is passed to `{fname}`, which takes an `int`, but `{}` has decimals.",
                        s.name, s.init_text
                    ),
                )
                .label(e.range, format!("passed to `{fname}` here"))
                .help(format!("{lead} Write `{fixed}`."))
                .fix(format!("Change to {fixed}"), s.init_range, fixed.clone())
            }));
            return out.push(e);
        }
        if e.ty == Ty::Str && want == Ty::Text {
            self.report(diag(|| Diagnostic::error(
                        "P0317",
                        e.range,
                        "players read this, so it must be text, but this is a string",
                    )
                    .help("a `string` is internal and never translated; write the words as a text literal here")));
        } else {
            self.expect(&e, want, &format!("`{fname}`'s `{pname}`"));
        }
        out.push(e);
    }

    /// `callee(args)`. What is called is worked out in a function of its own; only
    /// the kinds of call are told apart here (call K).
    fn call(
        &mut self,
        callee: Option<ast::Expr<'_>>,
        args: &[ast::Arg<'_>],
        range: TextRange,
        expected: Option<Ty>,
        how: How,
    ) -> Expr {
        let Some(callee) = callee else {
            return error_expr(range);
        };
        match self.callee(callee) {
            Callee::Mint(base, m) => self.mint_call(base, m, args, range),
            Callee::TypeFn(base, m) => self.type_fn(base, m, args, range, how),
            Callee::Case(base, n) => self.case_call(base, n, args, range),
            Callee::Realm(base, name) => self.realm_call(base.range(), name, args, range, how),
            Callee::Method(base, name) => {
                if self.member_through_self(base, name) {
                    return error_expr(range);
                }
                if self.cell {
                    self.cell_edit_set(base, name, args, range);
                }
                let receiver = self.receiver(base);
                self.chained(base, receiver, name, Some(args), range, how)
            }
            Callee::OptMethod(base, name) => self.opt_call(base, name, args, range, how),
            Callee::ToInt(t) => self.to_int(t, args, range),
            Callee::Struct(t, ty) => self.struct_call(t, ty, args, range),
            Callee::Place(t) => self.place_call(t, args, range),
            Callee::DotCase(n) => self.dot_case_call(n, args, expected, range),
            Callee::HolderOwn(t) => self.holder_own_call(t, args, range, how),
            Callee::TopFn(ci, t) => {
                let none = Box::new(error_expr(t.range));
                self.holder_call(ci, none, t, Some(args), range, how)
            }
            Callee::OwnFn(t) => self.component_call(self.comp_index, t, Some(args), range, how),
            Callee::Own(t) => self.own_call(t, args, range, how),
            Callee::Print(level, t) => self.print_call(level, t, args, range),
            Callee::Other => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0904",
                        callee.range(),
                        "only named functions can be called in this compiler",
                    )
                }));
                error_expr(range)
            }
        }
    }

    /// What kind of thing a call's callee names.
    fn callee<'a>(&self, callee: ast::Expr<'a>) -> Callee<'a> {
        match callee.kind() {
            // `Coins.mint(n, reason: "…")` [O7].
            AK::Field {
                base: Some(base),
                name: Some(m),
            } if matches!(base.kind(), AK::Name(t) if self.cx.amounts.contains(&t.text)) => {
                Callee::Mint(base, m)
            }
            // `Step.keep(velocity)`.
            AK::Field {
                base: Some(base),
                name: Some(n),
            } if matches!(self.type_expr(base), Some(Ty::Payload(_))) => Callee::Case(base, n),
            // `print.warn(…)`, `print.error(…)` (debugging decisions, 2026-11-09).
            AK::Field {
                base: Some(base),
                name: Some(n),
            } if matches!(base.kind(), AK::Name(t) if t.text == "print" && self.lookup("print").is_none())
                && matches!(n.text.as_str(), "warn" | "error") =>
            {
                Callee::Print(if n.text == "warn" { 1 } else { 2 }, n)
            }
            // `ItemStack.mint(…)`: made by the type itself [B7].
            AK::Field {
                base: Some(base),
                name: Some(m),
            } if matches!(base.kind(), AK::Name(t) if self.lookup(&t.text).is_none()
                && (matches!(self.cx.prelude.ty(&t.text), Some(Ty::Host(h)) if h.repr == crate::ty::Repr::Stack)
                    // `Loot.roll(…)` [B7; blocks-1b].
                    || (t.text == "Loot" && self.cx.prelude.ty("Loot").is_some()))) =>
            {
                Callee::TypeFn(base, m)
            }
            // `beltworks.Pos(x: 1, y: 2)`: a dependency's struct by its mod [X1].
            AK::Field {
                base: Some(_),
                name: Some(n),
            } if let Some(ty @ Ty::Struct(_)) = self.type_expr(callee) => Callee::Struct(n, ty),
            // `engine.Body(…)`: the engine's struct, which the mod's own of the name
            // hides [the owner's decision, 2026-12-04].
            AK::Field {
                base: Some(_),
                name: Some(n),
            } if let Some(ty @ Ty::Struct(_)) = self.engine_type(callee) => Callee::Struct(n, ty),
            // `engine.Loot.roll(…)`: the engine's type, which the mod's own of the
            // name hides [the owner's decision, 2026-12-04].
            AK::Field {
                base: Some(base),
                name: Some(m),
            } if self.engine_type(base).is_some() => Callee::TypeFn(base, m),
            AK::Field {
                base: Some(base),
                name: Some(name),
            } if self.names_realm(base) && !self.realm_member(&name.text) => {
                Callee::Realm(base, name)
            }
            AK::Field {
                base: Some(base),
                name: Some(name),
            } => Callee::Method(base, name),
            // `rounds?.cancel()`: called when `rounds` isn't `none` [F1].
            AK::OptField {
                base: Some(base),
                name: Some(name),
            } => Callee::OptMethod(base, name),
            AK::Name(t)
                if matches!(t.text.as_str(), "round" | "floor" | "ceil")
                    && self.component.func(&t.text).is_none() =>
            {
                Callee::ToInt(t)
            }
            // `Pull(toward: …, speed: …)`: a struct [A4].
            AK::Name(t)
                if self.lookup(&t.text).is_none()
                    && self.component.func(&t.text).is_none()
                    && let Some(sig) = self
                        .cx
                        .prelude
                        .strukt(self.cx.prelude.type_name_in(&self.component.file, &t.text)) =>
            {
                Callee::Struct(t, sig.ty)
            }
            // `BlockPos(x: 4, y: 64, z: -2)` [B6; areas].
            AK::Name(t)
                if self.lookup(&t.text).is_none()
                    && self.component.func(&t.text).is_none()
                    && t.text == "BlockPos"
                    && self.cx.prelude.ty(&t.text) == self.cx.prelude.host_ty("BlockPos") =>
            {
                Callee::Place(t)
            }
            // `.keep(velocity)`: a case with values, of the enum the context wants.
            AK::DotCase(Some(n)) => Callee::DotCase(n),
            AK::Name(t)
                if t.text == "print"
                    && self.lookup("print").is_none()
                    && self.component.func("print").is_none() =>
            {
                Callee::Print(0, t)
            }
            // A function at the top of a file [D4]: after the holder's own, which
            // is closer.
            AK::Name(t)
                if self.component.func(&t.text).is_none()
                    && self.lookup(&t.text).is_none()
                    && let Some(ci) = self.top_fn(&t.text) =>
            {
                Callee::TopFn(ci, t)
            }
            // A struct's or extended type's own function, or one of the type's.
            AK::Name(t) if !self.component.runs() && !self.component.on_editor() => {
                Callee::HolderOwn(t)
            }
            AK::Name(t) if self.component.func(&t.text).is_some() => Callee::OwnFn(t),
            // Not the component's own: a function of its entity, if it has one.
            AK::Name(t) => Callee::Own(t),
            _ => Callee::Other,
        }
    }

    fn own_call(
        &mut self,
        t: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        if let Some(e) = self.free_call(t, args, range, how) {
            return e;
        }
        // A block is no entity: a function that acts at a place reaches the world
        // (`play_cue(@crackle, at: p)`) [A6; the owner's decision, 2026-12-05].
        if self.component.is(KindClass::PerHandle)
            && let Some(e) = self.world_reaching_call(t, args, range, how)
        {
            return e;
        }
        // Not the component's own function: a function of its entity
        // (`play_sound(…)` plays from the entity) [decisions: calls default
        // sensibly]. A block is no entity.
        if !self.component.is(KindClass::PerHandle)
            && self.cx.prelude.member(Ty::Entity, &t.text).is_some()
        {
            let receiver = Box::new(Expr {
                kind: ExprKind::SelfEntity,
                ty: Ty::Entity,
                range: t.range,
            });
            return self.member(receiver, t, Some(args), range, how);
        }
        self.no_function(t);
        self.args_alone(Some(args));
        error_expr(range)
    }

    /// A call of one of the prelude's free functions by its bare name (`min`,
    /// `max`, `random`, `now`, `random_offset`, and the refused `after`), in any
    /// function: a component's, a struct's or an `extend`'s. `None` for any other
    /// name. None of these is a function of an entity (the prelude has none so
    /// named), so a component's entity functions can't hide them.
    fn free_call(
        &mut self,
        t: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Option<Expr> {
        // The greater or the lesser of two numbers.
        if matches!(t.text.as_str(), "max" | "min") {
            return Some(self.min_max(t, args, range));
        }
        // `sin(angle)`, `sqrt(x)`, …: the engine's deterministic maths on every host
        // [P7].
        if MATHS_NAMES.contains(&t.text.as_str()) {
            return Some(self.maths_call(t, args, range));
        }
        // `random(in: 2..4)`: a whole number in a range, drawn from the world's seed
        // [T4].
        if t.text == "random" {
            return Some(self.random_call(t, args, range));
        }
        // `now()`: the real-world time, the world's own [A8]. `random_offset(within:
        // 2)`: a step to a block near, the world's too [B6].
        if matches!(t.text.as_str(), "now" | "random_offset")
            && let Some(w) = self.cx.prelude.global("world").cloned()
            && self
                .cx
                .prelude
                .member(w.result, &t.text)
                .is_some_and(|m| m.kind == MemberKind::Fn)
        {
            let missing = self.missing(&w, t.range);
            let receiver = Box::new(Expr {
                kind: ExprKind::HostCall {
                    binding: w.id,
                    receiver: Box::new(Expr {
                        kind: ExprKind::Error,
                        ty: Ty::Unit,
                        range: t.range,
                    }),
                    args: Vec::new(),
                    missing,
                },
                ty: w.result,
                range: t.range,
            });
            return Some(self.member(receiver, t, Some(args), range, how));
        }
        if t.text == "after" {
            return Some(self.after_call(t, args, range));
        }
        None
    }

    /// `after(7s, then: say_three)`: a call scheduled for later, the option M2
    /// rejected for `wait` (`examples/scripts/03-minigame/compare/nowait.pta`). Code
    /// waits where it stands, and the error says so at the line. A component's own
    /// function named `after` is an ordinary call and never comes here.
    fn after_call(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let delay = args
            .iter()
            .find(|a| a.label().is_none())
            .and_then(|a| a.value())
            .map(|v| v.0.text().trim().to_string())
            .filter(|d| !d.is_empty());
        let wait = delay.map_or_else(|| "wait".to_string(), |d| format!("wait {d}"));
        self.report(diag(|| {
            Diagnostic::error(
                "P0861",
                t.range,
                "Patina doesn't schedule calls: code waits where it stands",
            )
            .help(format!(
                "write `{wait}` and the steps after it, in one function; `start` that function to run it alongside"
            ))
        }));
        // The function handed over is part of the form refused above, not a value
        // of its own: only the other arguments are checked.
        for a in args {
            let handed = a.label().is_some_and(|l| l.text == "then")
                && a.value().is_some_and(
                    |v| matches!(v.kind(), AK::Name(n) if self.component.func(&n.text).is_some()),
                );
            if !handed && let Some(v) = a.value() {
                self.expr(v, None);
            }
        }
        error_expr(range)
    }

    /// There is no function `t` to call by its bare name.
    fn no_function(&mut self, t: &SyntaxToken) {
        // A struct two dependencies share, built bare: which is meant? [X1]
        if self.cx.prelude.clash(&t.text).is_some() {
            self.diags.push(crate::items::no_type(self.cx.prelude, t));
            return;
        }
        let mut known: Vec<&str> = self.component.fns.iter().map(|f| f.name.as_str()).collect();
        known.extend(
            self.cx
                .prelude
                .members_of(Ty::Entity)
                .filter(|m| m.kind == MemberKind::Fn)
                .map(|m| m.name.as_str()),
        );
        let mut d = Diagnostic::error(
            "P0208",
            t.range,
            format!("there is no function `{}`", t.text),
        );
        if let Some(c) = closest(&t.text, known.into_iter()) {
            d = d.help(format!("did you mean `{c}`?")).fix(
                format!("change it to `{c}`"),
                t.range,
                c.to_string(),
            );
        }
        self.diags.push(d);
    }

    fn holder_own_call(
        &mut self,
        t: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        // A struct's or extended type's own function, else (for an extended
        // type) one of the type's: `start(…)` in `extend Motions`.
        let me = self.lookup("self");
        let me_ty = self.component.holder.self_ty().unwrap_or(Ty::Error);
        let receiver = Box::new(Expr {
            kind: me.map_or(ExprKind::Error, ExprKind::Local),
            ty: if me.is_some() { me_ty } else { Ty::Error },
            range: t.range,
        });
        if self.component.func(&t.text).is_some() {
            return self.holder_call(
                self.comp_index as usize,
                receiver,
                t,
                Some(args),
                range,
                how,
            );
        }
        // Not the holder's, nor a function of its type: one of the prelude's free
        // functions (`min(a, b)` in `extend Vec3`).
        if self.cx.prelude.member(me_ty, &t.text).is_none()
            && let Some(e) = self.free_call(t, args, range, how)
        {
            return e;
        }
        // A function at the top of a file has no value to call one on [D4].
        if self.component.is_free() {
            self.no_function(t);
            self.args_alone(Some(args));
            return error_expr(range);
        }
        // A glue on a block has no entity: a function that acts at a place reaches
        // the world (`play_cue(@crackle, at: self.position)`) [A6; the owner's
        // decision, 2026-12-05].
        if me_ty == Ty::FoundBlock
            && let Some(e) = self.world_reaching_call(t, args, range, how)
        {
            return e;
        }
        self.member(receiver, t, Some(args), range, how)
    }

    /// A bare call, where there is no entity (a block's code, a glue on a block), of
    /// an entity's function that acts at a place it is given rather than on the
    /// entity ([`WORLD_REACHING`]): it reaches the world, as it would from an entity
    /// [A6; the owner's decision, 2026-12-05]. `None` for any other name.
    fn world_reaching_call(
        &mut self,
        t: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Option<Expr> {
        let member = self.cx.prelude.member(Ty::Entity, &t.text)?;
        if !WORLD_REACHING.contains(&member.target.as_deref()?) {
            return None;
        }
        // The function reads no entity of it: the run's own stands in.
        let receiver = Box::new(Expr {
            kind: ExprKind::SelfEntity,
            ty: Ty::Entity,
            range: t.range,
        });
        Some(self.member(receiver, t, Some(args), range, how))
    }

    fn dot_case_call(
        &mut self,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        expected: Option<Ty>,
        range: TextRange,
    ) -> Expr {
        match expected.map(|t| t.inner().unwrap_or(t)) {
            Some(ty @ Ty::Payload(_)) => self.case_value(ty, n, Some(args), range),
            _ => {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0209",
                        n.range,
                        format!("`.{}` doesn't say which enum it comes from", n.text),
                    )
                    .help("write the enum's name before it, or use it where the type is known")
                }));
                for a in args {
                    if let Some(v) = a.value() {
                        self.expr(v, None);
                    }
                }
                error_expr(range)
            }
        }
    }

    fn struct_call(
        &mut self,
        t: &SyntaxToken,
        ty: Ty,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let Some(sig) = self.cx.prelude.struct_of(ty) else {
            return error_expr(range);
        };
        self.struct_lit(sig, t, args, range)
    }

    /// `BlockPos(x: 4, y: 64, z: -2)`: a block's place from three whole numbers,
    /// each labelled as a struct's fields are (a value named as its axis is written
    /// once, `BlockPos(x, y, z: 0)`), in any code [B6; areas].
    fn place_call(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let Some(pos) = self.cx.prelude.host_ty("BlockPos") else {
            return error_expr(range);
        };
        let axes = crate::ty::StructTy {
            name: "BlockPos".into(),
            fields: ["x", "y", "z"]
                .into_iter()
                .map(|n| (n.to_string(), Ty::Int))
                .collect(),
            unique: false,
            host: false,
        };
        let sig = crate::prelude::StructSig {
            name: "BlockPos".into(),
            ty: Ty::strukt(axes),
            defaults: vec![None; 3],
            broken: vec![false; 3],
            field_ranges: vec![t.range; 3],
            traits: Vec::new(),
            public: false,
            file: String::new(),
            name_range: t.range,
            refs: vec![None; 3],
            scripts: vec![false; 3],
            any_of: vec![false; 3],
        };
        let mut e = self.struct_lit(&sig, t, args, range);
        // Its three numbers, as the place's flat values are.
        if !e.ty.is_error() {
            e.ty = pos;
        }
        e
    }

    fn opt_call(
        &mut self,
        base: ast::Expr<'_>,
        name: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        // `item.Glowing?.glow()` in an item's code: a trait function on the run's
        // own stack [items-1, R12.5]. Told apart out of line: this frame is on the
        // stack while `base` and the call are checked (review_depth).
        if self.on_item_trait(base) {
            return self.item_trait_call(base, name, args, range, how);
        }
        self.opt_member(base, name, Some(args), range, how)
    }

    /// `base?.name` read, or called with `call`: the member of the value when it is
    /// there, else `none`; a call that gives nothing does nothing [F1, F11]. An
    /// optional chain gives an optional: `x?.players` is a `[Player]?`, and a member
    /// that is itself optional is not wrapped again (`x?.target` of an `Entity?`
    /// is an `Entity?`). `entity.Freezable?.freeze()` and `player.CoinPurse?.add(1)`
    /// ask the entity first ([`Self::asked_base`]) [C2, X3].
    #[inline(never)]
    fn opt_member(
        &mut self,
        base: ast::Expr<'_>,
        name: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let value = self.asked_base(base);
        self.opt_member_on(value, name, call, range, how)
    }

    /// [`Self::opt_member`] of the value before the `?.`, already checked.
    fn opt_member_on(
        &mut self,
        value: Expr,
        name: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
        how: How,
    ) -> Expr {
        let inner = match value.ty {
            Ty::Opt(t) => *t,
            Ty::Error => {
                self.args_alone(call);
                return error_expr(range);
            }
            // `crypt.Waves?.total()` read as a value: another world's component is
            // called through `?.` only as a statement, a call that gives nothing, as
            // `?.` on an item's own stack is (P0908) [O8; reach].
            Ty::Remote(_)
                if matches!(&value.kind, ExprKind::HostCall { receiver, .. }
                    if self.cx.prelude.member(receiver.ty, "open_carrier").is_some()) =>
            {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0908",
                        name.range,
                        "another world's component is reached with `?.` only to call a function that gives nothing, as a statement of its own",
                    )
                    .help("call a function of it that gives nothing, as a statement: `crypt.Waves?.start()`")
                }));
                self.args_alone(call);
                return error_expr(range);
            }
            other => {
                let what = self.a(other);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0327",
                        name.range,
                        format!(
                            "`?.` is for a value that might be `none`, but this is always {what}"
                        ),
                    )
                    .fix(
                        "use `.`",
                        TextRange::new(name.range.start - 2, name.range.start),
                        ".",
                    )
                }));
                self.args_alone(call);
                return error_expr(range);
            }
        };
        self.scopes.push(Vec::new());
        // What the value is known to carry (a query's first) the name carries too.
        let init = matches!(inner, Ty::Entity | Ty::Player).then(|| value.clone());
        let local = self.declare("?", inner, false, value.range, init);
        let receiver = Box::new(Expr {
            kind: ExprKind::Local(local),
            ty: inner,
            range: value.range,
        });
        let then = self.member(receiver, name, call, range, how);
        self.scopes.pop();
        chain_of(value, local, then, range)
    }

    /// The value before a `?.`: `x.Name` asks the entity `x` for its component or
    /// the thing on it that offers trait `Name`, as `x.Name?` does, so
    /// `player.CoinPurse?.add(1)` is called only when the player carries one [C2,
    /// X3]. Anything else is checked as it is.
    #[inline(never)]
    fn asked_base(&mut self, base: ast::Expr<'_>) -> Expr {
        match self.asked_shape(base) {
            Some((src, n)) => self.asked_or_member(src, n, base.range()),
            None => self.expr(base, None),
        }
    }

    /// `x.Name` whose `Name` is a component (the mod's or a dependency's) or a trait
    /// an entity may be asked for: `x` and the name.
    fn asked_shape<'a>(&self, e: ast::Expr<'a>) -> Option<(ast::Expr<'a>, &'a SyntaxToken)> {
        let AK::Field {
            base: Some(src),
            name: Some(n),
        } = e.kind()
        else {
            return None;
        };
        let named = self.component_named(&n.text).is_some()
            || self.cx.prelude.traits.iter().any(|t| t.name == n.text);
        named.then_some((src, n))
    }

    /// `x.Name` where an entity may lack `Name`: on an entity or a player, what
    /// `x.Name?` gives; on anything else (`world.Waves`), the member as `.` reads
    /// it.
    #[inline(never)]
    fn asked_or_member(&mut self, src: ast::Expr<'_>, n: &SyntaxToken, range: TextRange) -> Expr {
        let on = self.receiver(src);
        if matches!(on.ty, Ty::Entity | Ty::Player) {
            return self.asked_on(*on, n, range);
        }
        self.member(on, n, None, range, How::default())
    }

    /// `item.Glowing?.glow(…)`: a function trait `t` promises, called on the item
    /// run's own stack through the one item component of its kind that offers it
    /// (another mod's, on the same kind); nothing when none does [items-1, R12.5].
    /// The item's own offer is its own function, called directly. Like every `?.`
    /// call, it gives nothing; here it can't fail either (P0908).
    #[inline(never)]
    fn item_trait_call(
        &mut self,
        base: ast::Expr<'_>,
        name: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        let AK::Field {
            base: Some(stack),
            name: Some(tr),
        } = base.kind()
        else {
            unreachable!("told apart by `on_item_trait`")
        };
        let Some(t) = self
            .cx
            .prelude
            .traits
            .iter()
            .position(|x| x.name == tr.text)
        else {
            unreachable!("told apart by `on_item_trait`")
        };
        let t = t as u16;
        if self.component.offers.iter().any(|(o, _)| *o == t) {
            return self.component_call(self.comp_index, name, Some(args), range, how);
        }
        let receiver = self.receiver(stack);
        let MemberOf::TraitFn(_, mi) = self.trait_value_member(t, name, true) else {
            return error_expr(range);
        };
        let (gives, fails) = {
            let f = &self.cx.prelude.traits[t as usize].fns[mi];
            (f.ret, f.fails.is_some())
        };
        if gives != Ty::Unit || fails {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0908",
                    name.range,
                    "this compiler takes `?.` only to call a function that gives nothing and can't fail",
                )
            }));
            return error_expr(range);
        }
        self.trait_call(receiver, t, mi, name.range, Some(args), range, how)
    }

    /// Whether `base` of a `?.` call is `item.<Trait>` in an item's code
    /// ([`Self::item_trait_call`]).
    #[inline(never)]
    fn on_item_trait(&self, base: ast::Expr<'_>) -> bool {
        if let AK::Field {
            base: Some(stack),
            name: Some(tr),
        } = base.kind()
        {
            self.component.is(KindClass::PerHandleWithState)
                && matches!(stack.kind(), AK::Name(s) if s.text == "item")
                && self.cx.prelude.traits.iter().any(|x| x.name == tr.text)
        } else {
            false
        }
    }

    /// The value a member is read from or called on.
    fn receiver(&mut self, base: ast::Expr<'_>) -> Box<Expr> {
        // A map may stand here, to be asked what it holds [A5].
        self.map_ok = true;
        Box::new(self.expr(base, None))
    }

    /// A map read as a whole, where only its entries can be [A5]: said, and the
    /// value is an error from here on.
    #[inline(never)]
    #[cold]
    fn not_a_map_value(&mut self, out: &mut Expr) {
        let range = out.range;
        *out = error_expr(range);
        self.report(diag(|| {
            Diagnostic::error(
                "P0920",
                range,
                "a map is read by its keys in this compiler: `listings[id]`, `listings.values`, or a loop over it",
            )
            .help("a map that holds something unique stays in its var: it can't be copied, passed or given back")
        }));
    }

    /// The var of the body's own component that a map is, as what it is asked of
    /// stands: its index, its key's type and its value's [A5].
    fn map_of(&mut self, m: &Expr) -> Option<(usize, Ty, Ty)> {
        match (&m.kind, m.ty) {
            (ExprKind::Var(i), Ty::Map(kv)) => Some((*i, kv.0, kv.1)),
            (_, t) if t.is_error() => None,
            (_, Ty::Map(_)) => {
                let at = m.range;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0920",
                        at,
                        "a map is read and changed in its own component's var in this compiler",
                    )
                    .help("call a function of its component that does it")
                }));
                None
            }
            _ => None,
        }
    }

    /// `listings[id]`: an entry by its key, a `V?` [A5]; `foes[2]`: a list's item
    /// at that place, from 0, a `T?` [T3].
    fn index(
        &mut self,
        e: ast::Expr<'_>,
        base: Option<ast::Expr<'_>>,
        args: &[ast::Arg<'_>],
    ) -> Expr {
        let range = e.range();
        let Some(b) = base else {
            return error_expr(range);
        };
        let m = self.receiver(b);
        if let Some(item) = m.ty.item() {
            // `foes[2]`: the item at that place, from 0, if there is one
            // [T3; lang-core-2].
            let Some(index) = self.list_index(args, range) else {
                return error_expr(range);
            };
            return Expr {
                kind: ExprKind::ListAt {
                    list: m,
                    index: Box::new(index),
                },
                ty: Ty::opt(item),
                range,
            };
        }
        if m.ty.is_error() {
            self.args_alone(Some(args));
            return error_expr(range);
        }
        // `name[2]`: the character at that place, from 0, as a one-character
        // string, if there is one [the owner's decision, 2026-12-05].
        if m.ty == Ty::Str {
            let Some(index) = self.str_index(args, range) else {
                return error_expr(range);
            };
            return Expr {
                kind: ExprKind::StrOp {
                    op: StrOp::At,
                    s: m,
                    arg: Some(Box::new(index)),
                },
                ty: Ty::opt(Ty::Str),
                range,
            };
        }
        let Some((key_ty, value_ty)) = m.ty.map_types() else {
            let what = self.a(m.ty);
            let at = m.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    at,
                    format!("only a map is read by a key in brackets, and this is {what}"),
                )
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        };
        let Some((key, or)) = self.map_key_or(args, key_ty, value_ty, range) else {
            return error_expr(range);
        };
        match (&m.kind, or) {
            // A component var's map asked by its name, as before [A5].
            (ExprKind::Var(i), None) => Expr {
                kind: ExprKind::MapKey {
                    op: MapOp::Get,
                    var: *i,
                    key: Box::new(key),
                },
                ty: Ty::opt(value_ty),
                range,
            },
            (_, or) => {
                let ty = if or.is_some() {
                    value_ty
                } else {
                    Ty::opt(value_ty)
                };
                Expr {
                    kind: ExprKind::MapAt {
                        op: MapOp::Get,
                        home: map_home(m),
                        key: Box::new(key),
                        or: or.map(Box::new),
                    },
                    ty,
                    range,
                }
            }
        }
    }

    /// The key in a map's brackets and its default, if one is given:
    /// `m[key]`, `m[key, or: default]` [A5; lang-core-2].
    fn map_key_or(
        &mut self,
        args: &[ast::Arg<'_>],
        key_ty: Ty,
        value_ty: Ty,
        range: TextRange,
    ) -> Option<(Expr, Option<Expr>)> {
        match args {
            [k, d] if k.label().is_none() && d.label().is_some_and(|l| l.text == "or") => {
                let key = self.expr(k.value()?, Some(key_ty));
                self.expect(&key, key_ty, "the key");
                let or = self.expr(d.value()?, Some(value_ty));
                self.expect(&or, value_ty, "the default");
                Some((key, Some(or)))
            }
            _ => self.map_key(args, key_ty, range).map(|k| (k, None)),
        }
    }

    /// The key in a map's brackets, or a map function's one argument: one value,
    /// bare. `[key, or: default]` is not built.
    fn map_key(&mut self, args: &[ast::Arg<'_>], key_ty: Ty, range: TextRange) -> Option<Expr> {
        if let Some(l) = args.iter().find_map(|a| a.label()) {
            let at = l.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    at,
                    "a map takes its key alone, or its key and a default: `scores[team, or: 0]`",
                )
            }));
            self.args_alone(Some(args));
            return None;
        }
        let [one] = args else {
            self.report(diag(|| {
                Diagnostic::error("P0920", range, "a map takes one key")
            }));
            self.args_alone(Some(args));
            return None;
        };
        let v = one.value()?;
        let key = self.expr(v, Some(key_ty));
        self.expect(&key, key_ty, "the key");
        Some(key)
    }

    /// What a map is asked by name: `count`, `keys`, `values`, `contains(k)` and
    /// `remove(k)` [A5].
    fn map_member(
        &mut self,
        m: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let Some((key_ty, value_ty)) = m.ty.map_types() else {
            self.args_alone(call);
            return error_expr(range);
        };
        // Not a component var's map read by its name: what it is asked, of the
        // map wherever it is [lang-core-2].
        let ExprKind::Var(var) = m.kind else {
            return self.map_member_at(m, n, call, range);
        };
        let all = |op: MapAll, ty: Ty| Expr {
            kind: ExprKind::MapAll { op, var },
            ty,
            range,
        };
        match (n.text.as_str(), call) {
            ("count", None) => all(MapAll::Count, Ty::Int),
            ("keys", None) => all(MapAll::Keys, Ty::list(key_ty)),
            ("values", None) => all(MapAll::Values, Ty::list(value_ty)),
            ("contains" | "remove", Some(args)) => {
                let Some(key) = self.map_key(args, key_ty, range) else {
                    return error_expr(range);
                };
                let (op, ty) = if n.text == "remove" {
                    (MapOp::Remove, Ty::opt(value_ty))
                } else {
                    (MapOp::Contains, Ty::Bool)
                };
                Expr {
                    kind: ExprKind::MapKey {
                        op,
                        var,
                        key: Box::new(key),
                    },
                    ty,
                    range,
                }
            }
            (name, _) => {
                self.args_alone(call);
                let word = name.to_string();
                self.report(diag(|| {
                    Diagnostic::error(
                        if call.is_some() { "P0206" } else { "P0205" },
                        n.range,
                        format!("a map has no `{word}` in this compiler"),
                    )
                    .help("a map has `count`, `keys`, `values`, `contains(key)` and `remove(key)`, its entries `map[key]`, and can be looped over with `for key, value in map`")
                }));
                error_expr(range)
            }
        }
    }

    /// What a map that is not a component var's is asked: `count`, `keys`,
    /// `values`, `contains(k)`, and `remove(k)` from a `var` local [lang-core-2].
    #[inline(never)]
    fn map_member_at(
        &mut self,
        m: Box<Expr>,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let Some((key_ty, value_ty)) = m.ty.map_types() else {
            return error_expr(range);
        };
        let all = |op: MapAll, ty: Ty, map: Box<Expr>| Expr {
            kind: ExprKind::MapAllOf { op, map },
            ty,
            range,
        };
        match (n.text.as_str(), call) {
            ("count", None) => all(MapAll::Count, Ty::Int, m),
            ("keys", None) => all(MapAll::Keys, Ty::list(key_ty), m),
            ("values", None) => all(MapAll::Values, Ty::list(value_ty), m),
            ("contains" | "remove", Some(args)) => {
                let Some(key) = self.map_key(args, key_ty, range) else {
                    return error_expr(range);
                };
                let (op, ty) = if n.text == "remove" {
                    (MapOp::Remove, Ty::opt(value_ty))
                } else {
                    (MapOp::Contains, Ty::Bool)
                };
                let home = if op == MapOp::Remove {
                    match m.kind {
                        ExprKind::Local(id) if self.locals[id.0 as usize].mutable => {
                            MapHome::Local(id)
                        }
                        _ => {
                            self.map_not_a_place(&m, "`remove`");
                            return error_expr(range);
                        }
                    }
                } else {
                    map_home(m)
                };
                Expr {
                    kind: ExprKind::MapAt {
                        op,
                        home,
                        key: Box::new(key),
                        or: None,
                    },
                    ty,
                    range,
                }
            }
            (name, _) => {
                self.args_alone(call);
                let word = name.to_string();
                self.report(diag(|| {
                    Diagnostic::error(
                        if call.is_some() { "P0206" } else { "P0205" },
                        n.range,
                        format!("a map has no `{word}` in this compiler"),
                    )
                    .help("a map has `count`, `keys`, `values`, `contains(key)` and `remove(key)`, its entries `map[key]`, and can be looped over with `for key, value in map`")
                }));
                error_expr(range)
            }
        }
    }

    /// A change to a map that is not kept where it can change: said.
    fn map_not_a_place(&mut self, m: &Expr, what: &str) {
        if m.ty.is_error() {
            return;
        }
        let at = m.range;
        let what = what.to_string();
        self.report(diag(|| {
            Diagnostic::error("P0920", at, format!("{what} changes a map kept in a `var`")).help(
                "keep it in a `var` first: `var counts = …`, then put it back where it came from",
            )
        }));
    }

    /// `listings[id] = value`: an entry added, or put in place of what its key
    /// held [A5]. Set with `=` alone.
    fn map_set(
        &mut self,
        base: Option<ast::Expr<'_>>,
        args: &[ast::Arg<'_>],
        op: Option<&SyntaxToken>,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Option<Stmt> {
        let base = base?;
        // `xs[i] = v` on a list kept in a `var` [lang-core-2].
        if let AK::Name(t) = base.kind() {
            let ty = match self.lookup(&t.text) {
                Some(id) => Some(self.locals[id.0 as usize].ty),
                None => self.component.var(&t.text).map(|(_, v)| self.var_ty(v)),
            };
            if ty.is_some_and(|t| t.item().is_some()) {
                return self.list_set(base, args, op, value, range);
            }
        }
        let m = self.receiver(base);
        if let (Some((key_ty, value_ty)), false) = (
            m.ty.map_types(),
            matches!(m.kind, ExprKind::Var(_)) && op.is_none(),
        ) {
            return self.map_set_at(m, key_ty, value_ty, args, op, value, range);
        }
        let Some((var, key_ty, value_ty)) = self.map_of(&m) else {
            if !m.ty.is_error() && !matches!(m.ty, Ty::Map(_)) && m.ty.item().is_none() {
                let what = self.a(m.ty);
                let at = m.range;
                let string = m.ty == Ty::Str;
                self.report(diag(|| {
                    let d = Diagnostic::error(
                        "P0920",
                        at,
                        format!("only a map is set by a key in brackets, and this is {what}"),
                    );
                    // `name[2]` reads a character; a string is never changed in place.
                    if string {
                        d.help("a string's `name[i]` is read, never set: make the new string from its pieces, `first(n)` and `last(n)`")
                    } else {
                        d
                    }
                }));
            }
            self.args_alone(Some(args));
            if let Some(v) = value {
                self.expr(v, None);
            }
            return None;
        };
        if let Some(op) = op {
            let at = op.range;
            let word = op.text.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    at,
                    format!("a map's entry is set with `=`, not `{word}`, in this compiler"),
                )
                .help("work the new value out and put it in: `scores[k] = (scores[k] ?? 0) + 1`")
            }));
        }
        let key = self.map_key(args, key_ty, range)?;
        let value = self.expr(value?, Some(value_ty));
        self.expect(&value, value_ty, "the entry");
        Some(Stmt::MapSet {
            var,
            key: Box::new(key),
            value,
            range,
        })
    }

    /// `xs[i] = v` (and `xs[i] += v`): the list in its place made again with item
    /// `i` replaced [lang-core-2].
    #[inline(never)]
    fn list_set(
        &mut self,
        base: ast::Expr<'_>,
        args: &[ast::Arg<'_>],
        op: Option<&SyntaxToken>,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Option<Stmt> {
        let (place, ty, name) = self.place(base)?;
        let item = ty.item()?;
        let read = Expr {
            kind: match place {
                Place::Local(id) => ExprKind::Local(id),
                Place::Var(i) => ExprKind::Var(i),
                Place::BlockProp(_) => return None,
            },
            ty,
            range: base.range(),
        };
        let index = self.list_index(args, range)?;
        let bin = match op.map(|o| o.text.as_str()) {
            None => None,
            Some("+=") => Some(BinOp::Add),
            Some("-=") => Some(BinOp::Sub),
            Some("*=") if item == Ty::Int => Some(BinOp::Mul),
            Some(_) => {
                let (at, word, what) = (
                    op.map_or(range, |o| o.range),
                    op.map(|o| o.text.clone()).unwrap_or_default(),
                    self.a(item),
                );
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0305",
                        at,
                        format!("`{word}` doesn't work on an item of `{name}`, which holds {what}"),
                    )
                    .help("work the new value out and put it in: `xs[i] = …`")
                }));
                return None;
            }
        };
        if bin.is_some() && item != Ty::Int && !item.is_floating() && !item.is_error() {
            let (at, word, what) = (
                op.map_or(range, |o| o.range),
                op.map(|o| o.text.clone()).unwrap_or_default(),
                self.a(item),
            );
            self.report(diag(|| {
                Diagnostic::error(
                    "P0305",
                    at,
                    format!("`{word}` works on numbers, but `{name}` holds {what}"),
                )
            }));
            return None;
        }
        let value = self.expr(value?, Some(item));
        self.expect(&value, item, "the item");
        Some(Stmt::Assign {
            place,
            op: None,
            value: Expr {
                kind: ExprKind::ListSet {
                    list: Box::new(read),
                    index: Box::new(index),
                    op: bin,
                    value: Box::new(value),
                },
                ty,
                range,
            },
            range,
        })
    }

    /// `xs.insert(v, at: i)` and `xs.remove(at: i)` on a list kept in a `var`
    /// [lang-core-2].
    #[inline(never)]
    fn list_edit(
        &mut self,
        list: Box<Expr>,
        edit: ListEdit,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let item = list.ty.item().unwrap_or(Ty::Error);
        let what = if edit == ListEdit::Insert {
            "`insert`"
        } else {
            "`remove`"
        };
        let Some(place) = self.list_place(&list, what) else {
            self.args_alone(Some(args));
            return error_expr(range);
        };
        let at_arg = args
            .iter()
            .find(|a| a.label().is_some_and(|l| l.text == "at"));
        let bare: Vec<&ast::Arg<'_>> = args.iter().filter(|a| a.label().is_none()).collect();
        let shape_ok = match edit {
            ListEdit::Insert => at_arg.is_some() && bare.len() == 1 && args.len() == 2,
            _ => at_arg.is_some() && args.len() == 1,
        };
        if !shape_ok {
            let help = if edit == ListEdit::Insert {
                "as in `queue.insert(player, at: 0)`"
            } else {
                "as in `queue.remove(at: 0)`: a list's items go by their place"
            };
            self.report(diag(|| {
                Diagnostic::error("P0206", range, format!("{what} takes {help}"))
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        }
        // Worked out as written: the value, then where.
        let value = match edit {
            ListEdit::Insert => {
                let v = bare[0].value().map(|v| self.expr(v, Some(item)));
                if let Some(v) = &v {
                    self.expect(v, item, "the item");
                }
                v.map(Box::new)
            }
            _ => None,
        };
        let index = at_arg.and_then(|a| a.value()).map(|v| {
            let i = self.expr(v, Some(Ty::Int));
            self.expect(&i, Ty::Int, "where");
            Box::new(i)
        });
        let ty = match edit {
            ListEdit::RemoveAt => Ty::opt(item),
            _ => Ty::Unit,
        };
        Expr {
            kind: ExprKind::ListEdit {
                edit,
                place,
                index,
                value,
            },
            ty,
            range,
        }
    }

    /// `m[k] = v` on a map a `var` local holds, and `m[k, or: d] += v` on one a
    /// local or a component var holds: the key worked out once, into a local no
    /// source names [A5; lang-core-2].
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn map_set_at(
        &mut self,
        m: Box<Expr>,
        key_ty: Ty,
        value_ty: Ty,
        args: &[ast::Arg<'_>],
        op: Option<&SyntaxToken>,
        value: Option<ast::Expr<'_>>,
        range: TextRange,
    ) -> Option<Stmt> {
        let local = match m.kind {
            ExprKind::Local(id) if self.locals[id.0 as usize].mutable => Some(id),
            ExprKind::Var(_) => None,
            _ => {
                self.map_not_a_place(&m, "putting an entry in");
                self.args_alone(Some(args));
                return None;
            }
        };
        let Some(op) = op else {
            // `m[k] = v` on a local's map.
            let key = self.map_key(args, key_ty, range)?;
            let value = self.expr(value?, Some(value_ty));
            self.expect(&value, value_ty, "the entry");
            return Some(Stmt::Expr(Expr {
                kind: ExprKind::MapPut {
                    local: local?,
                    key: Box::new(key),
                    value: Box::new(value),
                },
                ty: Ty::Unit,
                range,
            }));
        };
        let bin = match op.text.as_str() {
            "+=" => BinOp::Add,
            "-=" => BinOp::Sub,
            "*=" => BinOp::Mul,
            _ => BinOp::FDiv,
        };
        let (key, or) = self.map_key_or(args, key_ty, value_ty, range)?;
        let Some(or) = or else {
            let (at, word) = (op.range, op.text.clone());
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    at,
                    format!("`{word}` through a key needs a default for a missing key"),
                )
                .help("give one: `scores[team, or: 0] += 1`")
            }));
            return None;
        };
        if value_ty != Ty::Int && !value_ty.is_floating() {
            let (at, word, what) = (op.range, op.text.clone(), self.a(value_ty));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0305",
                    at,
                    format!("`{word}` works on numbers, and this map holds {what}"),
                )
            }));
            return None;
        }
        let x = self.expr(value?, Some(value_ty));
        self.expect(&x, value_ty, "the value");
        // The key once, in a local no source names.
        let at = key.range;
        let held = self.declare("key#", key_ty, false, at, None);
        self.pending.push(Stmt::Let {
            local: held,
            init: key,
            range: at,
        });
        let read_key = || Expr {
            kind: ExprKind::Local(held),
            ty: key_ty,
            range: at,
        };
        let home = match local {
            Some(id) => MapHome::Local(id),
            None => MapHome::Value(m.clone()),
        };
        let old = Expr {
            kind: ExprKind::MapAt {
                op: MapOp::Get,
                home,
                key: Box::new(read_key()),
                or: Some(Box::new(or)),
            },
            ty: value_ty,
            range,
        };
        let new = Expr {
            kind: ExprKind::Binary(bin, Box::new(old), Box::new(x)),
            ty: value_ty,
            range,
        };
        Some(match (local, m.kind) {
            (Some(id), _) => Stmt::Expr(Expr {
                kind: ExprKind::MapPut {
                    local: id,
                    key: Box::new(read_key()),
                    value: Box::new(new),
                },
                ty: Ty::Unit,
                range,
            }),
            (None, ExprKind::Var(var)) => Stmt::MapSet {
                var,
                key: Box::new(read_key()),
                value: new,
                range,
            },
            _ => return None,
        })
    }

    /// `for id, listing in listings`: each entry, as the map was when the loop
    /// began [A5].
    fn for_map(
        &mut self,
        name: &SyntaxToken,
        second: &SyntaxToken,
        f: ast::ForStmt<'_>,
        range: TextRange,
    ) -> Option<Stmt> {
        let l = f.list()?;
        self.map_ok = true;
        let m = self.expr(l, None);
        // Not a component var's map read by its name: over the map wherever it is
        // [lang-core-2].
        if let (Some((key_ty, value_ty)), false) =
            (m.ty.map_types(), matches!(m.kind, ExprKind::Var(_)))
        {
            self.scopes.push(Vec::new());
            self.local_name(name);
            let key = self.declare(&name.text, key_ty, false, name.range, None);
            self.local_name(second);
            let value = self.declare(&second.text, value_ty, false, second.range, None);
            self.list_loops.push((name.range, true, false));
            let body = self.loop_body(f.body());
            self.list_loops.pop();
            self.scopes.pop();
            return Some(Stmt::ForMapAt {
                key,
                value,
                map: m,
                body,
                range,
            });
        }
        let found = self.map_of(&m);
        if found.is_none() && !m.ty.is_error() && !matches!(m.ty, Ty::Map(_)) {
            let what = self.a(m.ty);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0920",
                    second.range,
                    format!("two names go over a map, its keys and its values, and this is {what}"),
                )
                .help("over a list, name its items alone: `for foe in foes`")
            }));
        }
        let (var, key_ty, value_ty) = found.unwrap_or((0, Ty::Error, Ty::Error));
        self.scopes.push(Vec::new());
        self.local_name(name);
        let key = self.declare(&name.text, key_ty, false, name.range, None);
        self.local_name(second);
        let value = self.declare(&second.text, value_ty, false, second.range, None);
        // The loop goes over this run's copy of the map: nothing in it waits.
        self.list_loops.push((name.range, true, false));
        let body = self.loop_body(f.body());
        self.list_loops.pop();
        self.scopes.pop();
        found?;
        Some(Stmt::ForMap {
            key,
            value,
            var,
            body,
            range,
        })
    }

    fn case_call(
        &mut self,
        base: ast::Expr<'_>,
        n: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let ty = self.type_expr(base).unwrap_or(Ty::Error);
        self.case_value(ty, n, Some(args), range)
    }

    fn mint_call(
        &mut self,
        base: ast::Expr<'_>,
        m: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let AK::Name(t) = base.kind() else {
            unreachable!()
        };
        let am = self
            .cx
            .amounts
            .iter()
            .position(|a| *a == t.text)
            .unwrap_or(0) as u16;
        if m.text != "mint" {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0206",
                    m.range,
                    format!("{} has no function `{}`", t.text, m.text),
                )
                .help(format!(
                    "{} are made with `{}.mint(n, reason: \"…\")`",
                    t.text, t.text
                ))
            }));
            return error_expr(range);
        }
        let params = vec![
            ("count".to_string(), Ty::Int),
            ("reason".to_string(), Ty::Str),
        ];
        let before = std::mem::replace(
            &mut self.counting,
            args.first()
                .and_then(|x| x.value())
                .map(|v| (v.range(), t.text.to_lowercase(), false)),
        );
        let mut checked = self.args("mint", &params, args, range);
        self.counting = before;
        if checked.len() < 2 {
            return error_expr(range);
        }
        let reason = checked.pop().unwrap_or_else(|| error_expr(range));
        let count = checked.pop().unwrap_or_else(|| error_expr(range));
        Expr {
            kind: ExprKind::Mint {
                amount: am,
                count: Box::new(count),
                reason: Box::new(reason),
            },
            ty: Ty::Amount(am),
            range,
        }
    }

    /// `ItemStack.mint(kind, count:, reason:)`: a function of a type of the host's,
    /// called on the type [B7]. A mint's reason is fixed text, a literal or a
    /// setting, so the ledger names each source by what the code says, not by what
    /// a run worked out.
    fn type_fn(
        &mut self,
        base: ast::Expr<'_>,
        m: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr {
        // `ItemStack`, or `engine.Loot` for the engine's type the mod's own hides.
        let (ty, at) = match base.kind() {
            AK::Name(t) => (self.cx.prelude.ty(&t.text), t.range),
            _ => (self.engine_type(base), base.range()),
        };
        let Some(ty) = ty else {
            return error_expr(range);
        };
        if m.text == "mint" {
            for a in args {
                if a.label().is_some_and(|l| l.text == "reason")
                    && let Some(v) = a.value()
                    && !self.fixed_text(v)
                {
                    let at = v.range();
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0467",
                            at,
                            "a mint's reason is fixed text: a literal or a setting",
                        )
                        .help("the economy report names each source by its reason: write it out, as `reason: \"nightbloom picked\"`")
                    }));
                }
            }
        }
        let receiver = Box::new(Expr {
            kind: ExprKind::Error,
            ty,
            range: at,
        });
        let mut out = self.member(receiver, m, Some(args), range, how);
        // Called on the type, it is given no value of it: nothing goes first.
        if let ExprKind::HostCall { receiver, .. } = &mut out.kind {
            **receiver = Expr {
                kind: ExprKind::Error,
                ty: Ty::Unit,
                range: at,
            };
        }
        out
    }

    /// The type expression `e` names, where it names one rather than a value:
    /// `Speed`, as this file names it (its own, or what it imports), or
    /// `beltworks.Speed`, a dependency's by its mod (a `-` of its id written `_`)
    /// [X1; the owner's decisions, 2026-12-04].
    fn type_expr(&self, e: ast::Expr<'_>) -> Option<Ty> {
        let prelude = self.cx.prelude;
        match e.kind() {
            AK::Name(t) if self.lookup(&t.text).is_none() => {
                prelude.ty(prelude.type_name_in(&self.component.file, &t.text))
            }
            AK::Field {
                base: Some(b),
                name: Some(n),
            } => {
                let AK::Name(q) = b.kind() else {
                    return None;
                };
                let a_value = self.lookup(&q.text).is_some()
                    || self.component.var(&q.text).is_some()
                    || self.component.setting(&q.text).is_some()
                    || self.component.need(&q.text).is_some();
                let [id] = prelude.mods_written(&q.text)[..] else {
                    return None;
                };
                if a_value {
                    return None;
                }
                let held = prelude.type_of_mod(id, &n.text);
                prelude.ty(held).filter(|_| prelude.mod_of(held) == id)
            }
            _ => None,
        }
    }

    /// `engine.Loot` (`e`): the engine's type of the name, which the mod's own type
    /// of the name hides in its code (`struct Loot`) [the owner's decision,
    /// 2026-12-04]. `engine` is no keyword: a local or member so named is that.
    fn engine_type(&self, e: ast::Expr<'_>) -> Option<Ty> {
        let AK::Field {
            base: Some(b),
            name: Some(n),
        } = e.kind()
        else {
            return None;
        };
        let AK::Name(q) = b.kind() else {
            return None;
        };
        let named_otherwise = self.lookup(&q.text).is_some()
            || self.component.var(&q.text).is_some()
            || self.component.setting(&q.text).is_some()
            || self.component.need(&q.text).is_some();
        if q.text != self.cx.prelude.host_qualifier() || named_otherwise {
            return None;
        }
        self.cx.prelude.host_ty(&n.text)
    }

    /// Whether `v` is fixed text: a string literal with nothing worked into it, or
    /// a setting.
    fn fixed_text(&self, v: ast::Expr<'_>) -> bool {
        match v.kind() {
            AK::Literal(t) => t.kind == SyntaxKind::Str && !t.text.contains('{'),
            AK::Name(t) => {
                self.lookup(&t.text).is_none() && self.component.setting(&t.text).is_some()
            }
            _ => false,
        }
    }

    /// `random(in: 2..4)`: a whole number from the first to the last, both in,
    /// drawn from the world's seed so replays match [T4]. The range is written in
    /// the call, as a `for` writes one; it is no value anywhere else.
    fn random_call(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        if let [a] = args
            && a.label().is_some_and(|l| l.text == "from")
        {
            return self.random_from(*a, range);
        }
        let given = match args {
            [a] if a.label().is_some_and(|l| l.text == "in") => a.value(),
            _ => None,
        };
        let Some(given) = given else {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0468",
                    t.range,
                    "`random` takes a range: `random(in: 2..4)`",
                )
            }));
            self.args_alone(Some(args));
            return error_expr(range);
        };
        let ends = match given.kind() {
            AK::Binary {
                lhs: Some(l),
                op,
                rhs: Some(r),
            } if op.text == ".." => Some((l, r)),
            _ => None,
        };
        // Any other range: a value of it [T4].
        let Some((l, r)) = ends else {
            let r = self.expr(given, None);
            return self.random_in(r, range);
        };
        let low = self.expr(l, Some(Ty::Int));
        let high = self.expr(r, Some(Ty::Int));
        if low.ty.is_error() || high.ty.is_error() {
            return error_expr(range);
        }
        // Two ints written in the call: as before lang-core-1.
        if low.ty == Ty::Int && high.ty == Ty::Int {
            self.count_past_end(&low, &high, l, r);
            return Expr {
                kind: ExprKind::Random {
                    low: Box::new(low),
                    high: Box::new(high),
                },
                ty: Ty::Int,
                range,
            };
        }
        // Floats or quantities written in the call: `random(in: 1s..3s)`, a bare `0`
        // taking the other end's unit.
        let (mut low, mut high) = (low, high);
        if low.ty != high.ty && !self.coerce_zero(&mut low, high.ty) {
            self.coerce_zero(&mut high, low.ty);
        }
        if !(low.ty.is_floating() && high.ty == low.ty) {
            let (x, y) = (self.a(low.ty), self.a(high.ty));
            let at = given.range();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0469",
                    at,
                    format!("`random(in:)` takes a range of ints, floats or quantities, and this is from {x} to {y}"),
                )
            }));
            return error_expr(range);
        }
        let of = low.ty;
        let r = Expr {
            kind: ExprKind::RangeOf {
                from: Box::new(low),
                to: Box::new(high),
                step: None,
                kind: RangeKind::To,
            },
            ty: Ty::range(of),
            range: given.range(),
        };
        self.random_in(r, range)
    }

    /// `random(in: r)` over a range worked out: one of its values [T4].
    fn random_in(&mut self, r: Expr, range: TextRange) -> Expr {
        let Some(of) = r.ty.range_of() else {
            if !r.ty.is_error() {
                let what = self.a(r.ty);
                let at = r.range;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0469",
                        at,
                        format!("`random(in:)` takes a range, and this is {what}"),
                    )
                    .help("as in `random(in: 2..4)` or `random(in: 1s..3s)`")
                }));
            }
            return error_expr(range);
        };
        Expr {
            kind: ExprKind::RandomIn(Box::new(r)),
            ty: of,
            range,
        }
    }

    /// s2: `edit` in a brush's `cell` [E3, E4]. Said already, with its fix, when it
    /// is `edit.set` of the cell's own position ([`Self::cell_edit_set`]).
    #[inline(never)]
    fn edit_in_cell(&mut self, at: TextRange) {
        if self.quiet == Some(at) {
            self.quiet = None;
            return;
        }
        let mask = self.mask;
        self.report(diag(|| cell_edit(at, mask)));
    }

    /// s2 with its fix: `edit.set(at, block)` in `cell`, where `at` is the cell's own
    /// position, is `return block` [E3].
    #[inline(never)]
    fn cell_edit_set(
        &mut self,
        base: ast::Expr<'_>,
        name: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) {
        let AK::Name(t) = base.kind() else {
            return;
        };
        let edits = self
            .cx
            .prelude
            .global(&t.text)
            .is_some_and(|g| g.target.as_deref() == Some(crate::editor::EDIT));
        if !edits || name.text != "set" || args.len() != 2 {
            return;
        }
        let labelled = |a: &ast::Arg<'_>, want: &str| a.label().is_none_or(|l| l.text == want);
        if !labelled(&args[0], "at") || !labelled(&args[1], "block") {
            return;
        }
        let own = match args[0].value().map(|v| v.kind()) {
            Some(AK::Name(a)) => Some(&a.text) == self.cell_at.as_ref(),
            _ => false,
        };
        let Some(block) = args[1].value() else {
            return;
        };
        if !own {
            return;
        }
        let at = t.range;
        let insert = format!("return {}", block.0.text());
        self.report(diag(|| {
            cell_edit(at, false).fix("Return the block", range, insert)
        }));
        self.quiet = Some(at);
    }

    /// s1: a host member of the world that changes it, in a brush's code: refused,
    /// since a brush changes the world through its stroke [E4]. True when refused
    /// (reported).
    #[inline(never)]
    fn brush_world_change(
        &mut self,
        receiver: &Expr,
        member: &crate::prelude::HostMember,
        at: TextRange,
    ) -> bool {
        if member.reads || Some(member.receiver) != self.cx.prelude.host_ty("World") {
            return false;
        }
        let block_edit = member
            .fails
            .is_some_and(|f| Some(f) == self.cx.prelude.host_ty("EditError"));
        let whole = TextRange::new(receiver.range.start.min(at.start), at.end);
        let name = member.name.clone();
        // The stroke's own form of the call: its callee, then its arguments' labels.
        let (callee, mut edits) = match self.brush_fix.take() {
            Some((target, callee, edits)) if member.target.as_deref() == Some(target.as_str()) => {
                (callee, edits)
            }
            _ => ("edit.set", Vec::new()),
        };
        edits.insert(
            0,
            crate::diag::Edit {
                range: whole,
                insert: callee.to_string(),
                file: None,
            },
        );
        self.report(diag(|| {
            if block_edit {
                Diagnostic::error("P0946", at, "In a brush, edits go to the stroke: `edit.`")
                    .help("Then the whole stroke previews before you let go, commits as one change, and undoes in one step.")
                    .fix_edits(format!("Use {callee}"), edits)
            } else {
                Diagnostic::error(
                    "P0946",
                    at,
                    format!(
                        "a brush changes the world only through its stroke, and `{name}` would change the game"
                    ),
                )
                .help("a brush paints with `edit.`: the stroke previews, commits as one change and undoes in one step")
            }
        }));
        true
    }

    /// `.up`: a direction, one metre long, as the prelude's `Vec3.up` [E5].
    #[inline(never)]
    fn direction(&mut self, n: &SyntaxToken, range: TextRange) -> Expr {
        let member = self
            .cx
            .prelude
            .ty("Vec3")
            .and_then(|v| self.cx.prelude.member(v, &n.text).cloned());
        let Some(m) = member else {
            return error_expr(range);
        };
        let missing = self.missing(&m, n.range);
        Expr {
            kind: ExprKind::HostCall {
                binding: m.id,
                receiver: Box::new(Expr {
                    kind: ExprKind::Error,
                    ty: Ty::Unit,
                    range,
                }),
                args: Vec::new(),
                missing,
            },
            ty: m.result,
            range,
        }
    }

    /// Editor code's host calls refused [E4, E5]: in a brush, s1 (a change to the
    /// world, [`Self::brush_world_change`]); in a gizmo, a handle's drag whose
    /// `sets:` is no setting ([`Self::drag_sets`]). True when refused (reported).
    #[inline(never)]
    fn editor_call_refused(
        &mut self,
        receiver: &Expr,
        member: &crate::prelude::HostMember,
        args: &[Expr],
        at: TextRange,
    ) -> bool {
        if self.component.is(KindClass::Tool) {
            return self.brush_world_change(receiver, member, at);
        }
        self.quiet = None;
        if std::mem::take(&mut self.drag_refused) {
            return true;
        }
        member.target.as_deref() == Some(crate::editor::DRAG) && !self.drag_sets(member, args)
    }

    /// What is checked of a host call before its arguments are: `block.near`'s
    /// `within` [B6], and a handle's `sets:` in a gizmo, said as s3 before the
    /// argument's type is (P0948) [E5].
    #[inline(never)]
    fn host_precheck(&mut self, member: &crate::prelude::HostMember, args: &[ast::Arg<'_>]) {
        match member.target.as_deref() {
            Some("guest:block.near") => self.near_within(args),
            Some(t @ ("guest:input.held" | "guest:input.value")) => self.input_action(t, args),
            Some(t @ ("guest:world.set_block" | "guest:world.break_block"))
                if self.component.is(KindClass::Tool) =>
            {
                let (callee, edits) = brush_edit_fix(t, args);
                self.brush_fix = Some((t.to_string(), callee, edits));
            }
            Some(crate::editor::DRAG) if self.component.is(KindClass::AttachmentFor) => {
                let sets = args
                    .iter()
                    .find(|a| a.label().is_some_and(|l| l.text == "sets"))
                    .and_then(|a| a.value());
                let Some(AK::Name(t)) = sets.map(|v| v.kind()) else {
                    return;
                };
                let Some((v, _)) = self.component.var(&t.text) else {
                    return;
                };
                let want = member
                    .params
                    .iter()
                    .find(|p| p.name == "sets")
                    .map(|p| p.ty);
                let fix = self
                    .component
                    .settings
                    .iter()
                    .find(|s| Some(s.ty) == want)
                    .map(|s| s.name.clone());
                let name = self.component.vars[v].name.clone();
                let at = t.range;
                self.report(diag(|| {
                    let d = Diagnostic::error(
                        "P0948",
                        at,
                        format!("Handles set settings (`let`), and `{name}` is state (`var`)."),
                    )
                    .help("State belongs to the running game. Handles change what a designer would type in the inspector.");
                    match fix {
                        Some(f) => d.fix(format!("Set {f}"), at, f),
                        None => d,
                    }
                }));
                self.quiet = Some(at);
                self.drag_refused = true;
            }
            _ => {}
        }
    }

    /// `team.join(p)`, `team.leave(p)` and `team.disband()` [M6; client-team]:
    /// membership is the team's own state, so only its components change it: the
    /// code of a component that is a team kind, its key declared in the mod's
    /// `data/team_kinds/` (P0871).
    #[inline(never)]
    fn team_change(&mut self, name: &str, at: TextRange) {
        let prelude = self.cx.prelude;
        let key = format!(
            "{}:{}",
            prelude.key_ns(&prelude.module),
            crate::items::snake(&self.component.name)
        );
        if self.component.is_attached() && self.cx.assets.has(&key, "team_kind") {
            return;
        }
        let comp = self.component.name.clone();
        let name = name.to_string();
        self.report(diag(|| {
            Diagnostic::error(
                "P0871",
                at,
                format!(
                    "`{name}` changes a team's members, which only a team kind's component does, and `{comp}` isn't one"
                ),
            )
            .help(format!(
                "declare `{key}` in `data/team_kinds/` to make `{comp}` a kind of team, or have that kind's component do it"
            ))
        }));
    }

    /// `input.held(@a)` and `input.value(@a)` [P1, D5; client-team]: a Local action is
    /// client code's alone (P0514), and a button has no value to read (P0515). An
    /// action whose declaration says neither is let through.
    fn input_action(&mut self, target: &str, args: &[ast::Arg<'_>]) {
        let Some((key, at)) = args
            .first()
            .and_then(|a| a.value())
            .and_then(|v| match v.kind() {
                AK::Literal(t) if t.kind == SyntaxKind::Asset => {
                    Some((t.text.trim_start_matches('@').to_string(), t.range))
                }
                _ => None,
            })
        else {
            return;
        };
        let value = target == "guest:input.value";
        if self.component.client.is_none() && self.cx.assets.has(&key, "action_local") {
            let what = if value { "input.value" } else { "input.held" };
            let words = self.cx.prelude.words();
            self.report(diag(|| {
                crate::diag::common::local_action(words, at, &key, what)
            }));
        }
        if value && self.cx.assets.has(&key, "action_button") {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0515",
                    at,
                    format!("`@{key}` is a button: it has no value, only whether it is held"),
                )
                .help(format!("write `input.held(@{key})`; `value` reads an axis"))
            }));
        }
    }

    /// `.drag(sets: open_angle, …)`: the setting of the gizmo's component the handle
    /// sets, by its bare name. A handle sets what a designer would type in the
    /// inspector, never state (s3) [E5]. False when it is refused (reported).
    fn drag_sets(&mut self, member: &crate::prelude::HostMember, args: &[Expr]) -> bool {
        let Some(i) = member.params.iter().position(|p| p.name == "sets") else {
            return true;
        };
        let Some(given) = args.get(i) else {
            return true;
        };
        let want = member.params[i].ty;
        let fix = self
            .component
            .settings
            .iter()
            .find(|s| s.ty == want)
            .map(|s| s.name.clone());
        let component = self
            .component
            .for_type
            .as_ref()
            .map_or_else(|| self.component.name.clone(), |g| g.0.clone());
        let at = given.range;
        match given.kind {
            ExprKind::Setting(_) => true,
            // A mistake in it is said already.
            ExprKind::Error => false,
            ExprKind::Var(v) => {
                let name = self.component.vars[v].name.clone();
                self.report(diag(|| {
                    let d = Diagnostic::error(
                        "P0948",
                        at,
                        format!("Handles set settings (`let`), and `{name}` is state (`var`)."),
                    )
                    .help("State belongs to the running game. Handles change what a designer would type in the inspector.");
                    match fix {
                        Some(f) => d.fix(format!("Set {f}"), at, f),
                        None => d,
                    }
                }));
                false
            }
            _ => {
                self.report(diag(|| {
                    let d = Diagnostic::error(
                        "P0952",
                        at,
                        format!("`sets:` names a setting of `{component}`, which the handle sets"),
                    );
                    match fix {
                        Some(f) => d.fix(format!("Set {f}"), at, f),
                        None => d,
                    }
                }));
                false
            }
        }
    }

    /// `random(from: trees)`: one of the list's items, drawn as `random(in:)` draws
    /// its index [E2; rung 16]. The item itself: a run whose list is empty fails.
    /// The list is named (a setting or a local), so reading it twice reads it once.
    #[inline(never)]
    fn random_from(&mut self, a: ast::Arg<'_>, range: TextRange) -> Expr {
        let Some(v) = a.value() else {
            return error_expr(range);
        };
        let list = self.expr(v, None);
        if list.ty.is_error() {
            return error_expr(range);
        }
        let Some(item) = list.ty.item() else {
            let what = self.a(list.ty);
            let at = list.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0955",
                    at,
                    format!("`random(from:)` draws one item of a list, and this is {what}"),
                )
            }));
            return error_expr(range);
        };
        if !matches!(list.kind, ExprKind::Local(_) | ExprKind::Setting(_)) {
            let at = list.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0955",
                    at,
                    "`random(from:)` takes a list by its name in this compiler",
                )
                .help("name it first: `let trees = …`, then `random(from: trees)`")
            }));
            return error_expr(range);
        }
        let at = list.range;
        let int = |kind: ExprKind| Expr {
            kind,
            ty: Ty::Int,
            range: at,
        };
        let last = int(ExprKind::Binary(
            BinOp::Sub,
            Box::new(int(ExprKind::Count(Box::new(list.clone())))),
            Box::new(int(ExprKind::Int(1))),
        ));
        let index = int(ExprKind::Random {
            low: Box::new(int(ExprKind::Int(0))),
            high: Box::new(last),
        });
        Expr {
            kind: ExprKind::ListDraw {
                list: Box::new(list),
                index: Box::new(index),
            },
            ty: item,
            range,
        }
    }

    /// A block's `on every` [B4]: the engine's, set when the mod loads, so how
    /// often (and the chance) may use only the block's settings and numbers. Its
    /// code runs whenever the engine says: nothing reads the interval at a run.
    fn block_timer(&mut self, h: ast::Handler<'_>) {
        let Some(written) = h.interval() else {
            return;
        };
        // `on every 6min..10min`: a wait drawn between two times.
        let parts: Vec<ast::Expr<'_>> = match written.kind() {
            AK::Binary {
                lhs: Some(l),
                op,
                rhs: Some(r),
            } if op.text == ".."
                && h.every_random().is_none()
                && self.cx.prelude.words().chance(h).is_none() =>
            {
                vec![l, r]
            }
            _ => vec![written],
        };
        for x in parts {
            self.ticks_ok = true;
            let e = self.expr(x, Some(Ty::Time));
            self.ticks_ok = false;
            if !e.ty.is_error() && e.ty != Ty::Time {
                let what = self.a(e.ty);
                let at = x.range();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0510",
                        at,
                        format!("`every` takes a time, but this is {what}."),
                    )
                    .help("say how long between runs: `on every ~8min`")
                }));
            }
        }
        // A name that is no setting (P0471) and a chance outside 0 to 1 (P0470) leave
        // the timer with no form, and are said where the item is read
        // ([`crate::blocks::timer_refused`]). Said here: a chance whose value is in
        // range but isn't a float.
        let words = self.cx.prelude.words();
        let formed = crate::blocks::timer_form(h, words, self.component).is_some();
        if let Some(c) = words.chance(h) {
            let e = self.expr(c, Some(Ty::Float));
            if formed && !e.ty.is_error() && e.ty != Ty::Float {
                let at = c.range();
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0470",
                        at,
                        "a chance is a number from 0 to 1: `chance: 0.05` is one roll in twenty",
                    )
                }));
            }
        }
    }

    /// `block.near(@kind, within: 4)`: how far is a number or one of the block's
    /// settings, from 1 to 16 blocks, the farthest the engine looks [B6, E4].
    fn near_within(&mut self, args: &[ast::Arg<'_>]) {
        let given = args
            .iter()
            .find(|a| a.label().is_some_and(|l| l.text == "within"))
            .or_else(|| args.get(1).filter(|a| a.label().is_none()))
            .and_then(|a| a.value());
        let Some(v) = given else {
            return;
        };
        let said = match crate::blocks::number(v, self.component) {
            Some(x) if x.fract() != 0.0 || (1.0..=16.0).contains(&x) => return,
            Some(x) => format!("`near` looks from 1 to 16 blocks away, and this is {x}"),
            None => "`near` looks a fixed distance: a number from 1 to 16, or one of the block's settings".to_string(),
        };
        let at = v.range();
        self.report(diag(|| {
            Diagnostic::error("P0476", at, said).help("as in `block.near(@base:water, within: 4)`")
        }));
    }

    /// Whether `e` is `old.<name>` in an upgrade.
    fn is_old_field(&self, e: ast::Expr<'_>) -> bool {
        matches!(e.kind(), AK::Field { base: Some(b), name: Some(_) }
            if matches!(b.kind(), AK::Name(t) if self.old.as_deref() == Some(t.text.as_str())
                && self.lookup(&t.text).is_none()))
    }

    /// `old.time_left`: an older copy's var, typed from the newest earlier version
    /// that saved it, maybe missing [O5].
    fn old_field(&mut self, n: &SyntaxToken, range: TextRange) -> Expr {
        let ok = std::mem::replace(&mut self.old_ok, false);
        let old = self.old.clone().unwrap_or_default();
        let fields = self
            .component
            .upgrade
            .as_ref()
            .map(|u| u.old_fields.clone())
            .unwrap_or_default();
        let Some((_, ty)) = fields.iter().find(|(f, _)| *f == n.text) else {
            let mut d = Diagnostic::error(
                "P0963",
                n.range,
                format!(
                    "no earlier version of `{}` saved a var `{}`",
                    self.component.name, n.text
                ),
            );
            let known: Vec<&str> = fields.iter().map(|(f, _)| f.as_str()).collect();
            if let Some(c) = closest(&n.text, known.iter().copied()) {
                d = d.help(format!("did you mean `{old}.{c}`?")).fix(
                    format!("change it to `{c}`"),
                    n.range,
                    c.to_string(),
                );
            } else if known.is_empty() {
                d = d.help(
                    "an upgrade reads the vars older releases saved, and no older release of this component saved one it can read",
                );
            } else {
                d = d.help(format!("older copies saved: {}", known.join(", ")));
            }
            self.diags.push(d);
            return error_expr(range);
        };
        if !ok {
            self.report(diag(|| Diagnostic::error(
                    "P0964",
                    range,
                    format!(
                        "`{old}.{}` might be missing: an older copy may not have it",
                        n.text
                    ),
                )
                .help(format!(
                    "read it with `if let before = {old}.{0} {{ … }}`, or say what to use when it's missing: `{old}.{0} ?? …`",
                    n.text
                ))));
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::OldField(n.text.clone()),
            ty: Ty::opt(*ty),
            range,
        }
    }

    /// A maths function [P7]: `sin`, `cos` and `tan` of an angle, a plain number;
    /// `asin`, `acos` and `atan` of a plain number, an angle; `atan2(y, x)` of two
    /// values of one unit, or two plain numbers, the angle of the point (x, y);
    /// `sqrt` of a plain number, a plain number, or of a squared quantity (`d * d`),
    /// its kind; `exp`, `ln` and `pow` of plain numbers, a plain number [the owner's
    /// decision, 2026-12-05]. A plain number is no angle: it is offered its unit, as
    /// anywhere an angle is wanted (a bare `0` is one). A quantity is no plain number:
    /// it is made plain by dividing by its unit, as `round`'s is.
    fn maths_call(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        use crate::thir::Maths as M;
        let (f, angle_in, arity, mut ty) = match t.text.as_str() {
            "sin" => (M::Sin, true, 1, Ty::Float),
            "cos" => (M::Cos, true, 1, Ty::Float),
            "tan" => (M::Tan, true, 1, Ty::Float),
            "asin" => (M::Asin, false, 1, Ty::Angle),
            "acos" => (M::Acos, false, 1, Ty::Angle),
            "atan" => (M::Atan, false, 1, Ty::Angle),
            "atan2" => (M::Atan2, false, 2, Ty::Angle),
            "exp" => (M::Exp, false, 1, Ty::Float),
            "ln" => (M::Ln, false, 1, Ty::Float),
            "pow" => (M::Pow, false, 2, Ty::Float),
            _ => (M::Sqrt, false, 1, Ty::Float),
        };
        if args.len() != arity {
            let what = match (angle_in, f) {
                (true, _) => "one angle",
                (false, M::Atan2) => "two values of one unit",
                (false, M::Pow) => "two numbers",
                _ => "one number",
            };
            self.report(diag(|| {
                Diagnostic::error("P0216", range, format!("`{}` takes {what}", t.text))
            }));
            return error_expr(range);
        }
        if f == M::Atan2 {
            return self.atan2_call(args, range);
        }
        let mut xs = Vec::new();
        for arg in args {
            let Some(v) = arg.value() else {
                return error_expr(range);
            };
            let x = if angle_in {
                let x = self.expr(v, Some(Ty::Angle));
                let x = self.coerce(x, Ty::Angle);
                if !x.ty.fits(Ty::Angle) {
                    self.expect(&x, Ty::Angle, &format!("`{}`'s value", t.text));
                    return error_expr(range);
                }
                x
            } else {
                let x = self.expr(v, Some(Ty::Float));
                // The square root of a squared quantity is its kind: `sqrt(dx * dx +
                // dz * dz)` of distances is a distance [the owner's decision,
                // 2026-12-05].
                if f == M::Sqrt
                    && let Some(of) = x.ty.squared_of()
                {
                    ty = of;
                    xs.push(x);
                    continue;
                }
                if x.ty.has_unit() {
                    self.unit_refused(t, &x);
                    return error_expr(range);
                }
                let x = self.coerce(x, Ty::Float);
                if x.ty == Ty::Int {
                    *to_float(Box::new(x))
                } else {
                    if !x.ty.fits(Ty::Float) {
                        self.expect(&x, Ty::Float, &format!("`{}`'s value", t.text));
                        return error_expr(range);
                    }
                    x
                }
            };
            xs.push(x);
        }
        Expr {
            kind: ExprKind::Maths(f, xs),
            ty,
            range,
        }
    }

    /// P0217: a maths function of plain numbers given a quantity, or `sqrt` given one
    /// that isn't squared. Out of line: the expression path's frames stay small.
    #[inline(never)]
    #[cold]
    fn unit_refused(&mut self, t: &SyntaxToken, x: &Expr) {
        let one = one_of(x.ty);
        let (name, what) = (t.text.clone(), x.ty.a());
        let sqrt = name == "sqrt";
        self.report(diag(|| {
            let d = Diagnostic::error(
                "P0217",
                x.range,
                if sqrt {
                    format!("`sqrt` takes a plain number or a squared quantity, but this is {what}")
                } else {
                    format!("`{name}` takes a plain number, but this is {what}")
                },
            );
            if sqrt {
                d.help(format!(
                    "a quantity times its own kind is squared, and its square root is that kind again (`sqrt(dx * dx + dz * dz)`); or make it plain first by dividing by its unit: `sqrt(x / {one})`"
                ))
            } else {
                d.help(format!(
                    "make it plain first by dividing by its unit: `{name}(x / {one})`"
                ))
            }
        }));
    }

    /// `atan2(y, x)`: the angle of the point (x, y), of two values of one unit (two
    /// distances, two speeds, two squared distances) or of two plain numbers. The
    /// unit is the same on both sides, so the angle is the engine's `atan2` of the
    /// values as kept, the same bits [P7; the owner's decision, 2026-12-05]. A bare
    /// `0` takes the other's unit; a number written without one beside a quantity is
    /// offered it (P0324); two different units are P0311, as `min` of two is.
    fn atan2_call(&mut self, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let (Some(yv), Some(xv)) = (args[0].value(), args[1].value()) else {
            return error_expr(range);
        };
        let mut y = self.expr(yv, None);
        let want = if y.ty.has_unit() { y.ty } else { Ty::Float };
        let mut x = self.expr(xv, Some(want));
        if y.ty.is_error() || x.ty.is_error() {
            return error_expr(range);
        }
        if y.ty.is_floating() && x.ty == Ty::Int {
            self.coerce_zero(&mut x, y.ty);
        } else if x.ty.is_floating() && y.ty == Ty::Int {
            self.coerce_zero(&mut y, x.ty);
        }
        let plain = |t: Ty| matches!(t, Ty::Int | Ty::Float);
        for side in [&y, &x] {
            if !plain(side.ty) && !side.ty.has_unit() {
                self.expect(side, Ty::Float, "`atan2`'s value");
                return error_expr(range);
            }
        }
        if plain(y.ty) && plain(x.ty) {
            let float = |e: Expr| {
                if e.ty == Ty::Int {
                    *to_float(Box::new(e))
                } else {
                    e
                }
            };
            let (y, x) = (float(y), float(x));
            return Expr {
                kind: ExprKind::Maths(crate::thir::Maths::Atan2, vec![y, x]),
                ty: Ty::Angle,
                range,
            };
        }
        if y.ty != x.ty {
            // A number written without its unit beside a quantity: offered the unit.
            if y.ty.has_unit() && self.plain_number_given(&x, y.ty) {
                self.expect(&x, y.ty, "`atan2`'s second value");
                return error_expr(range);
            }
            if x.ty.has_unit() && self.plain_number_given(&y, x.ty) {
                self.expect(&y, x.ty, "`atan2`'s first value");
                return error_expr(range);
            }
            let (ay, ax) = (self.a(y.ty), self.a(x.ty));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0311",
                    x.range,
                    format!("`atan2` takes two values of one unit, and these are {ay} and {ax}"),
                )
                .help("give it two of a kind, as `atan2(dz, dx)` of two distances, or two plain numbers")
            }));
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::Maths(crate::thir::Maths::Atan2, vec![y, x]),
            ty: Ty::Angle,
            range,
        }
    }

    /// `round(x)`, `floor(x)`, `ceil(x)` [B8].
    #[allow(clippy::wrong_self_convention)]
    fn to_int(&mut self, t: &SyntaxToken, args: &[ast::Arg<'_>], range: TextRange) -> Expr {
        let mode = match t.text.as_str() {
            "floor" => RoundMode::Floor,
            "ceil" => RoundMode::Ceil,
            _ => RoundMode::Nearest,
        };
        let [arg] = args else {
            self.report(diag(|| {
                Diagnostic::error("P0216", range, format!("`{}` takes one number", t.text))
            }));
            return error_expr(range);
        };
        let Some(v) = arg.value() else {
            return error_expr(range);
        };
        let x = self.expr(v, Some(Ty::Float));
        if x.ty.has_unit() {
            let unit = one_of(x.ty);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0217",
                    x.range,
                    format!(
                        "`{}` takes a plain number, but this is {}",
                        t.text,
                        x.ty.a()
                    ),
                )
                .help(format!(
                    "make it plain first by dividing by its unit: `{}(x / {unit})`",
                    t.text
                ))
            }));
            return error_expr(range);
        }
        if x.ty == Ty::Int {
            // A whole number already.
            return x;
        }
        self.expect(&x, Ty::Float, &format!("`{}`'s value", t.text));
        Expr {
            kind: ExprKind::ToInt(mode, Box::new(x)),
            ty: Ty::Int,
            range,
        }
    }

    /// `a op b` as parsed: both sides are there and `op` is an operator.
    fn operator(
        &mut self,
        lhs: Option<ast::Expr<'_>>,
        op: &SyntaxToken,
        rhs: Option<ast::Expr<'_>>,
        range: TextRange,
        expected: Option<Ty>,
    ) -> Expr {
        let (Some(lhs), Some(rhs)) = (lhs, rhs) else {
            return error_expr(range);
        };
        let Some(bop) = BinOp::parse(&op.text) else {
            if matches!(op.text.as_str(), ".." | "until" | "down_to" | "step") {
                return self.range_expr(lhs, op, rhs, range, expected);
            }
            if op.text == "in" {
                return self.in_range(lhs, rhs, range);
            }
            return error_expr(range);
        };
        self.binary(bop, lhs, rhs, op.range, range, expected)
    }

    /// `a..b`, `a until b`, `a down_to b`, and any of them `step s`: a range of
    /// ints, or (`..` and `until` only) of a float or quantity, its ends of one
    /// type, a bare `0` taking the other end's unit [T4].
    #[inline(never)]
    fn range_expr(
        &mut self,
        lhs: ast::Expr<'_>,
        op: &SyntaxToken,
        rhs: ast::Expr<'_>,
        range: TextRange,
        expected: Option<Ty>,
    ) -> Expr {
        // `a..b step s`: the range written before `step`, then the step.
        let written = match lhs.kind() {
            AK::Paren(Some(inner)) => inner,
            _ => lhs,
        };
        let (from, word, to, step) = if op.text == "step" {
            match written.kind() {
                AK::Binary {
                    lhs: Some(a),
                    op: o,
                    rhs: Some(b),
                } if matches!(o.text.as_str(), ".." | "until" | "down_to") => (a, o, b, Some(rhs)),
                _ => {
                    self.expr(lhs, None);
                    self.expr(rhs, None);
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0921",
                            op.range,
                            "`step` goes after a range written out",
                        )
                        .help("as in `0..100 step 10`")
                    }));
                    return error_expr(range);
                }
            }
        } else {
            (lhs, op, rhs, None)
        };
        let want = expected.and_then(Ty::range_of);
        let mut a = self.expr(from, want);
        let mut b = self.expr(to, want.or(Some(a.ty)).filter(|t| t.is_floating()));
        if a.ty != b.ty && !self.coerce_zero(&mut a, b.ty) {
            self.coerce_zero(&mut b, a.ty);
        }
        let of = a.ty;
        if of.is_error() || b.ty.is_error() {
            return error_expr(range);
        }
        if !(of == Ty::Int || of.is_floating()) {
            let what = self.a(of);
            let at = a.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0921",
                    at,
                    format!("a range counts ints, floats or quantities, and this is {what}"),
                )
            }));
            return error_expr(range);
        }
        if b.ty != of {
            let (x, y) = (self.a(of), self.a(b.ty));
            let at = b.range;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0921",
                    at,
                    format!("a range's ends are of one type, and these are {x} and {y}"),
                )
            }));
            return error_expr(range);
        }
        let kind = match word.text.as_str() {
            ".." => RangeKind::To,
            "until" => RangeKind::Until,
            _ => RangeKind::DownTo,
        };
        if kind == RangeKind::To {
            self.count_past_end(&a, &b, from, to);
        }
        if of != Ty::Int && (kind == RangeKind::DownTo || step.is_some()) {
            let what = if step.is_some() {
                "`step`"
            } else {
                "`down_to`"
            };
            let name = of.name(&self.cx);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0921",
                    range,
                    format!("{what} counts whole numbers, and this range is of {name}s"),
                )
                .help("a range of floats or quantities is `a..b` or `a until b`")
            }));
            return error_expr(range);
        }
        let step = step.map(|s| {
            let e = self.expr(s, Some(Ty::Int));
            self.expect(&e, Ty::Int, "a range's step");
            if let ExprKind::Int(n) = e.kind
                && n <= 0
            {
                let at = e.range;
                self.report(diag(|| {
                    Diagnostic::error("P0921", at, "a range's step is above 0")
                        .help("count down with `down_to`: `10 down_to 0 step 2`")
                }));
            }
            Box::new(e)
        });
        Expr {
            kind: ExprKind::RangeOf {
                from: Box::new(a),
                to: Box::new(b),
                step,
                kind,
            },
            ty: Ty::range(of),
            range,
        }
    }

    /// `x in r`: whether `x` is in range `r`, `x` worked out first [T4].
    #[inline(never)]
    fn in_range(&mut self, lhs: ast::Expr<'_>, rhs: ast::Expr<'_>, range: TextRange) -> Expr {
        let mut value = self.expr(lhs, None);
        let want = (!value.ty.is_error()).then(|| Ty::range(value.ty));
        let r = self.expr(rhs, want);
        let Some(of) = r.ty.range_of() else {
            if !r.ty.is_error() {
                let what = self.a(r.ty);
                let at = r.range;
                let list = r.ty.item().is_some();
                self.report(diag(|| {
                    let d = Diagnostic::error(
                        "P0921",
                        at,
                        format!("`in` asks whether a value is in a range, and this is {what}"),
                    );
                    if list {
                        d.help("a list is asked whether it holds a value: `list.contains(x)`")
                    } else {
                        d.help("as in `if wave in 15..20`")
                    }
                }));
            }
            return error_expr(range);
        };
        if value.ty != of {
            self.coerce_zero(&mut value, of);
        }
        self.expect(&value, of, "the value");
        Expr {
            kind: ExprKind::InRange {
                value: Box::new(value),
                range: Box::new(r),
            },
            ty: Ty::Bool,
            range,
        }
    }

    /// `a op b`. Only the two sides are checked here, since that is where the checker
    /// goes a level deeper; what the operator makes of them is worked out in a
    /// function of its own, after both are back (call K).
    fn binary(
        &mut self,
        op: BinOp,
        lhs: ast::Expr<'_>,
        rhs: ast::Expr<'_>,
        op_range: TextRange,
        range: TextRange,
        expected: Option<Ty>,
    ) -> Expr {
        // `@game:golem == victim`: a key takes the type of what it is compared
        // with, as on the right, so that side is checked first.
        let key_first = matches!(op, BinOp::Eq | BinOp::Ne)
            && matches!(lhs.kind(), AK::Literal(t) if t.kind == SyntaxKind::Asset);
        let (a, b) = if key_first {
            let b = Box::new(self.expr(rhs, None));
            (Box::new(self.expr(lhs, Some(b.ty))), b)
        } else {
            // A whole-number literal on the left takes a float on the right (B8,
            // call G: `1 + 7 / 2` is 4.5), so it asks nothing of the right side: an
            // int wanted there would make the right's `/` an error (P0304).
            let literal_left = a_literal_int(lhs)
                && matches!(
                    op,
                    BinOp::Add | BinOp::Sub | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                );
            let a = Box::new(self.expr(lhs, left_wants(op)));
            let want = if literal_left && a.ty == Ty::Int {
                None
            } else {
                self.right_wants(op, a.ty)
            };
            (a, Box::new(self.expr(rhs, want)))
        };
        match op {
            BinOp::And | BinOp::Or => self.logic(op, a, b, op_range, range),
            BinOp::Eq | BinOp::Ne => self.equality(op, a, b, op_range, range),
            _ => self.arithmetic(op, a, b, op_range, range, expected),
        }
    }

    /// The type the right side of `op` is checked against, given the left's: a bare
    /// `0` or `.case` there takes it.
    fn right_wants(&self, op: BinOp, left: Ty) -> Option<Ty> {
        match op {
            BinOp::And | BinOp::Or => Some(Ty::Bool),
            BinOp::Eq | BinOp::Ne => Some(left),
            // A quantity scales by a plain number, and a rate is two kinds; `/`
            // divides whatever numbers it is given.
            BinOp::Mul | BinOp::FDiv => None,
            // A moment and a time, or two moments [A8].
            BinOp::Add if left == Ty::Moment => Some(Ty::Time),
            BinOp::Sub if left == Ty::Moment => None,
            _ if left == Ty::Moment => Some(Ty::Moment),
            // Two times of day compare [A8].
            _ if left == Ty::TimeOfDay => Some(Ty::TimeOfDay),
            _ if self.is_vec(left) => matches!(op, BinOp::Add | BinOp::Sub).then_some(left),
            _ if left.is_floating() => Some(left),
            _ => Some(Ty::Int),
        }
    }

    /// `a && b`, `a || b`.
    fn logic(
        &mut self,
        op: BinOp,
        a: Box<Expr>,
        b: Box<Expr>,
        op_range: TextRange,
        range: TextRange,
    ) -> Expr {
        for side in [&a, &b] {
            if !side.ty.fits(Ty::Bool) {
                let what = self.a(side.ty);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0311",
                        side.range,
                        format!("`{}` works on bools, but this is {what}", op.symbol()),
                    )
                    .label(op_range, "the operator")
                }));
            }
        }
        binary_of(op, a, b, Ty::Bool, range)
    }

    /// `liked.contains(drop.kind)`: whether an item is `==` to the value, which
    /// is worked out once (rung 12, decided A, 2026-11-16).
    fn list_contains(
        &mut self,
        list: Box<Expr>,
        item: Ty,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let value = match call.unwrap_or(&[]) {
            [one] if one.label().is_none() => one.value(),
            _ => None,
        };
        let Some(value) = value else {
            self.args_alone(call);
            self.report(diag(|| {
                Diagnostic::error("P0916", n.range, "`contains` takes one value, bare")
                    .help("as in `liked.contains(drop.kind)`")
            }));
            return error_expr(range);
        };
        let x = self.expr(value, Some(item));
        self.expect(&x, item, "what is looked for");
        if !item.is_error() && !self.equatable(item) {
            self.uncompared(item, n.range);
            return error_expr(range);
        }
        if x.ty.is_error() || item.is_error() {
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::ListFn {
                kind: ListFn::Contains,
                list,
                param: None,
                arg: Some(Box::new(body_of(x, item))),
            },
            ty: Ty::Bool,
            range,
        }
    }

    /// Whether this compiler compares values of `t` with `==`.
    fn equatable(&self, t: Ty) -> bool {
        let block = self.cx.prelude.asset_type("block");
        block.is_some_and(|b| t == b || matches!(t, Ty::Opt(inner) if *inner == b))
            // An asset by its key: `drop.kind == favourite` [H2].
            || matches!(t, Ty::Host(h) if h.repr == crate::ty::Repr::Asset)
            // One that may be missing is that asset only when it is there
            // (`brain.activity == @game:steal`) [H6; creatures-1].
            || matches!(t, Ty::Opt(inner) if matches!(*inner, Ty::Host(h) if h.repr == crate::ty::Repr::Asset))
            // Two entities are the same entity by their lasting ids, and one that
            // may be missing is that entity only when it is there
            // (`drop.dropped_by == friend`) [H6].
            || matches!(t, Ty::Entity)
            || matches!(t, Ty::Opt(inner) if *inner == Ty::Entity)
            // Two placed things or teams: the same by their lasting ids
            // (`party == team`) [M6; rung 13].
            || matches!(t, Ty::Host(h) if h.repr == crate::ty::Repr::Placed)
            // Two handles, the same by their values: two item ids are one item
            // (`id == item.id`) [O6].
            || matches!(t, Ty::Host(h) if h.repr == crate::ty::Repr::Handle)
            // Two block places, axis by axis, and two areas, the same when they hold
            // the same cells [B6; areas].
            || matches!(t, Ty::Host(h) if h.repr == crate::ty::Repr::BlockPos)
            || t.is_area()
            // Two lists, item by item at each place, and two structs, field by field,
            // when their items' or fields' types compare [T3, dec:1001].
            || match t {
                Ty::List(item) => self.equatable(*item),
                Ty::Struct(s) => s.fields.iter().all(|(_, f)| self.equatable(*f)),
                _ => false,
            }
            || matches!(
                t,
                Ty::Int
                    | Ty::Bool
                    | Ty::Str
                    | Ty::Float
                    | Ty::Angle
                    | Ty::Time
                    | Ty::Distance
                    | Ty::Enum(_)
                    | Ty::Moment
                    | Ty::TimeOfDay
                    // Two players are the same player by their lasting ids.
                    | Ty::Player
                    | Ty::Error
            )
    }

    /// Why `==` doesn't compare a list or a struct of `t`: the innermost struct
    /// with a field whose type it doesn't compare, that field, and its type
    /// (`Spot`'s `at`, a `Vec3`). None when it is a list's items themselves.
    fn uncompared_field(&self, t: Ty) -> Option<(String, String, Ty)> {
        match t {
            Ty::List(item) => self.uncompared_field(*item),
            Ty::Struct(s) => s
                .fields
                .iter()
                .find(|(_, f)| !self.equatable(*f))
                .map(|(name, f)| {
                    self.uncompared_field(*f)
                        .unwrap_or_else(|| (s.name.clone(), name.clone(), *f))
                }),
            _ => None,
        }
    }

    /// P0903 at `at` for comparing values of `t`, naming the field that keeps a
    /// list or struct of them from comparing.
    fn uncompared(&mut self, t: Ty, at: TextRange) {
        let what = t.name(&self.cx);
        let why = self
            .uncompared_field(t)
            .map(|(s, field, f)| (s, field, self.a(f)));
        self.report(diag(|| {
            let d = Diagnostic::error(
                "P0903",
                at,
                format!("comparing {what}s isn't supported by this compiler yet"),
            );
            match why {
                Some((s, field, f)) => d.help(format!(
                    "field `{field}` of `{s}` is {f}, which `==` doesn't compare"
                )),
                None => d,
            }
        }));
    }

    /// `a == b`, `a != b`. A value that may be `none` compared with `none` asks only
    /// whether it is there, so the type inside needs no `==` of its own
    /// (`road == none` of a `Path?`).
    fn equality(
        &mut self,
        op: BinOp,
        mut a: Box<Expr>,
        mut b: Box<Expr>,
        op_range: TextRange,
        range: TextRange,
    ) -> Expr {
        let ok = a.ty.fits(b.ty) || b.ty.fits(a.ty) || {
            self.coerce_zero(&mut b, a.ty) || self.coerce_zero(&mut a, b.ty)
        };
        // What this compiler compares ([`Self::equatable`]). Both sides are
        // asked: a value against one that may be missing (`5 == m`) fits, and is
        // not one of these. A type of block is the exception:
        // `world.block_at(p) != @base:grass` compares types, and no block where
        // none is loaded is not grass [B6].
        if !ok {
            let (x, y) = (self.a(b.ty), self.a(a.ty));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0312",
                    b.range,
                    format!(
                        "`{}` compares like with like, but this is {x} and the other side is {y}",
                        op.symbol()
                    ),
                )
                .label(op_range, "the comparison")
            }));
        } else if !(is_none_check(&a, &b)
            || is_none_check(&b, &a)
            || is_bare_case(&a, &b)
            || is_bare_case(&b, &a)
            || (self.equatable(a.ty) && self.equatable(b.ty)))
        {
            let odd = if self.equatable(a.ty) { b.ty } else { a.ty };
            self.uncompared(odd, op_range);
        }
        binary_of(op, a, b, Ty::Bool, range)
    }

    /// How much an amount holds, as a plain number: its cell's for the component's
    /// own var, the value's for one in flight [O7].
    fn amount_value(&mut self, x: Expr) -> Expr {
        let range = x.range;
        let kind = match x.kind {
            ExprKind::Var(var) => ExprKind::AmountVar {
                op: AmountOp::Value,
                var,
                name: self.component.vars[var].name.clone(),
                args: Vec::new(),
            },
            kind => ExprKind::AmountHeld {
                op: AmountOp::Value,
                target: Box::new(Expr {
                    kind,
                    ty: x.ty,
                    range,
                }),
                args: Vec::new(),
            },
        };
        Expr {
            kind,
            ty: Ty::Int,
            range,
        }
    }

    /// Arithmetic and ordering: ints with ints, floats and quantities with their own
    /// kind (a quantity scales by a plain float).
    fn arithmetic(
        &mut self,
        op: BinOp,
        mut a: Box<Expr>,
        mut b: Box<Expr>,
        op_range: TextRange,
        range: TextRange,
        expected: Option<Ty>,
    ) -> Expr {
        // A block's place and an offset [B6]: a place and an offset make a place,
        // and two offsets an offset; two places don't add.
        let blockpos = |t: Ty| matches!(t, Ty::Host(h) if h.repr == crate::ty::Repr::BlockPos);
        if blockpos(a.ty) || blockpos(b.ty) {
            if a.ty.is_error() || b.ty.is_error() {
                return error_expr(range);
            }
            let pos = self.cx.prelude.host_ty("BlockPos");
            let off = self.cx.prelude.host_ty("BlockOffset");
            let (at, bt) = (Some(a.ty), Some(b.ty));
            let ty = match op {
                BinOp::Add if at == pos && bt == off => pos,
                BinOp::Add if at == off && bt == pos => pos,
                BinOp::Sub if at == pos && bt == off => pos,
                BinOp::Add | BinOp::Sub if at == off && bt == off => off,
                _ => None,
            };
            let Some(ty) = ty else {
                let (x, y) = (self.a(a.ty), self.a(b.ty));
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0311",
                        b.range,
                        format!("`{}` doesn't work on {x} and {y}", op.symbol()),
                    )
                    .label(op_range, "the operator")
                    .help("a block's place takes an offset: `block.position + random_offset(within: 2)`")
                }));
                return error_expr(range);
            };
            return binary_of(op, a, b, ty, range);
        }
        // Places: added and taken away, scaled by a number or a quantity [P4].
        if self.is_vec(a.ty) || self.is_vec(b.ty) {
            let vec = if self.is_vec(a.ty) { a.ty } else { b.ty };
            if b.ty == Ty::Int {
                self.coerce_zero(&mut b, Ty::Float);
            }
            if a.ty == Ty::Int {
                self.coerce_zero(&mut a, Ty::Float);
            }
            let scalar = |t: Ty| t.is_floating();
            let ty = match op {
                BinOp::Add | BinOp::Sub if a.ty == b.ty => Some(vec),
                BinOp::Mul if self.is_vec(a.ty) && scalar(b.ty) => Some(vec),
                BinOp::Mul if scalar(a.ty) && self.is_vec(b.ty) => Some(vec),
                BinOp::FDiv if self.is_vec(a.ty) && scalar(b.ty) => Some(vec),
                _ => None,
            };
            if a.ty.is_error() || b.ty.is_error() {
                return error_expr(range);
            }
            let Some(ty) = ty else {
                let (x, y) = (self.a(a.ty), self.a(b.ty));
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0311",
                        b.range,
                        format!("`{}` doesn't work on {x} and {y}", op.symbol()),
                    )
                    .label(op_range, "the operator")
                }));
                return error_expr(range);
            };
            return binary_of(op, a, b, ty, range);
        }
        if a.ty.is_error() || b.ty.is_error() {
            let ty = match op {
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Ty::Bool,
                _ => Ty::Error,
            };
            return binary_of(op, a, b, ty, range);
        }
        let ordering = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        // An amount compares with a plain number: how much it holds [O7]. It is
        // never added to, taken from or scaled.
        if ordering && matches!(a.ty, Ty::Amount(_)) && b.ty == Ty::Int {
            a = Box::new(self.amount_value(*a));
        }
        if ordering && matches!(b.ty, Ty::Amount(_)) && a.ty == Ty::Int {
            b = Box::new(self.amount_value(*b));
        }
        // A moment and a time [A8]: a moment later or earlier, how long between two
        // moments, and which comes first.
        let moment = match (a.ty, b.ty, op) {
            (Ty::Moment, Ty::Time, BinOp::Add | BinOp::Sub)
            | (Ty::Time, Ty::Moment, BinOp::Add) => Some(Ty::Moment),
            (Ty::Moment, Ty::Moment, BinOp::Sub) => Some(Ty::Time),
            (Ty::Moment, Ty::Moment, _) if ordering => Some(Ty::Bool),
            // Two times of day: which comes first in the day [A8].
            (Ty::TimeOfDay, Ty::TimeOfDay, _) if ordering => Some(Ty::Bool),
            _ => None,
        };
        if let Some(ty) = moment {
            return binary_of(op, a, b, ty, range);
        }
        // A whole number beside a float or a quantity [B8, call G]. `*` and `/` take
        // it as the plain number it is (`t * 2`, `8min / 2`, `t * n`); `+`, `-` and
        // the comparisons take a bare `0` in the other side's unit, and any whole
        // number literal beside a plain float.
        let scales = matches!(op, BinOp::Mul | BinOp::FDiv);
        if op == BinOp::FDiv && a.ty == Ty::Int && b.ty == Ty::Int {
            // `/` always divides exactly: `7 / 2` is 3.5. A float never quietly
            // becomes an int, so where an int is wanted of it the mistake is the `/`.
            if expected == Some(Ty::Int) {
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0304",
                        op_range,
                        "`/` divides exactly, which gives a float; on ints use `div`",
                    )
                    .help("for whole-number division, use `div` (`7 div 2` is 3)")
                    .fix("use `div`", op_range, "div")
                }));
                return error_expr(range);
            }
            a = to_float(a);
            b = to_float(b);
        } else if a.ty.is_floating() && b.ty == Ty::Int {
            if scales {
                b = to_float(b);
            } else {
                self.coerce_zero(&mut b, a.ty);
            }
        } else if b.ty.is_floating() && a.ty == Ty::Int {
            if scales {
                a = to_float(a);
            } else {
                self.coerce_zero(&mut a, b.ty);
            }
        }
        let result = match (a.ty, b.ty, op) {
            (Ty::Int, Ty::Int, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) => Some(Ty::Bool),
            (Ty::Int, Ty::Int, _) => Some(Ty::Int),
            (x, y, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) if x == y && x.is_floating() => {
                Some(Ty::Bool)
            }
            (x, y, BinOp::Add | BinOp::Sub) if x == y && x.is_floating() => Some(x),
            (x, Ty::Float, BinOp::Mul | BinOp::FDiv) if x.is_floating() => Some(x),
            (Ty::Float, y, BinOp::Mul) if y.is_floating() => Some(y),
            (x, y, BinOp::FDiv) if x == y && x.has_unit() => Some(Ty::Float),
            // A quantity times its own kind is that kind squared (`dx * dx`, m²), and
            // over the kind the kind again; `sqrt` gives the kind back [P7; the
            // owner's decision, 2026-12-05].
            (x, y, BinOp::Mul) if x == y && x.is_quantity() => Some(Ty::squared(x)),
            (Ty::Squared(x), y, BinOp::FDiv) if *x == y => Some(y),
            // A rate: a speed for a time is a distance, a distance over a time a
            // speed [D10].
            (Ty::Speed, Ty::Time, BinOp::Mul) | (Ty::Time, Ty::Speed, BinOp::Mul) => {
                Some(Ty::Distance)
            }
            (Ty::Distance, Ty::Time, BinOp::FDiv) => Some(Ty::Speed),
            (Ty::Distance, Ty::Speed, BinOp::FDiv) => Some(Ty::Time),
            // An acceleration: a speed gained over a time, so for a time it is a
            // speed [P4, revised 2026-12-01].
            (Ty::Acceleration, Ty::Time, BinOp::Mul) | (Ty::Time, Ty::Acceleration, BinOp::Mul) => {
                Some(Ty::Speed)
            }
            (Ty::Speed, Ty::Time, BinOp::FDiv) => Some(Ty::Acceleration),
            (Ty::Speed, Ty::Acceleration, BinOp::FDiv) => Some(Ty::Time),
            // A spin: an angle over a time, so for a time it is an angle [D10].
            (Ty::Spin, Ty::Time, BinOp::Mul) | (Ty::Time, Ty::Spin, BinOp::Mul) => Some(Ty::Angle),
            (Ty::Angle, Ty::Time, BinOp::FDiv) => Some(Ty::Spin),
            (Ty::Angle, Ty::Spin, BinOp::FDiv) => Some(Ty::Time),
            // How often [T5]: one over a rate is the time between, a number over a
            // time is a rate, and a rate for a time is how many.
            (Ty::Float, Ty::Rate, BinOp::FDiv) => Some(Ty::Time),
            (Ty::Float, Ty::Time, BinOp::FDiv) => Some(Ty::Rate),
            (Ty::Rate, Ty::Time, BinOp::Mul) | (Ty::Time, Ty::Rate, BinOp::Mul) => Some(Ty::Float),
            _ => None,
        };
        let Some(ty) = result else {
            let (x, y) = (self.a(a.ty), self.a(b.ty));
            self.report(diag(|| {
                Diagnostic::error(
                    "P0311",
                    b.range,
                    format!("`{}` doesn't work on {x} and {y}", op.symbol()),
                )
                .label(op_range, "the operator")
            }));
            return error_expr(range);
        };
        if matches!(op, BinOp::Div | BinOp::Rem) && ty != Ty::Int {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0311",
                    op_range,
                    format!("`{}` works on ints", op.symbol()),
                )
            }));
            return error_expr(range);
        }
        binary_of(op, a, b, ty, range)
    }

    /// P0882: an item's handler waits in its own code [items-1]. Out of line: `may_wait`
    /// sits on the expression path, whose frames the depth tests bound.
    #[inline(never)]
    fn item_waits(&mut self, at: TextRange, what: &str) {
        self.report(diag(|| {
            Diagnostic::error(
                "P0882",
                at,
                format!("{what}, and an item's handler doesn't wait in this compiler yet"),
            )
            .help("put the waiting part in a function and `start` it: the task belongs to the item, and ends when it stops being active")
        }));
    }

    /// Whether a wait may stand here: in a component's function (not a struct's or an
    /// extended type's), one that can't fail, or a handler's or a timer's own code,
    /// which runs as a task; never among a started call's arguments or inside `defer`
    /// [M2, A2, A4, H5, T5].
    fn may_wait(&mut self, at: TextRange, what: &str) {
        // A task an item starts belongs to the item, and ends when the item stops
        // being active; its handlers' own code doesn't wait yet [O6; items-1].
        if self.component.is(KindClass::PerHandleWithState)
            && (self.timer || self.kind == BodyKind::Handler || self.handler_fn)
        {
            self.item_waits(at, what);
            return;
        }
        // A closure computes a value and nothing else [T3]: said alone, since the
        // closure is the one thing wrong.
        if self.closure.is_some() {
            self.closure_waits = true;
            self.report(diag(|| {
                Diagnostic::error(
                    "P0822",
                    at,
                    format!(
                        "{what}, and a closure computes a value and nothing else: it can't `wait`."
                    ),
                )
                .help("To do something for every item, use `for`.")
            }));
            return;
        }
        // Every value is kept across a wait (an entity, a thing, a list or a map is
        // found again when the call goes on); a loop that waits keeps what it loops
        // over only as below [lang-core-2].
        {
            // A loop over a list that waits keeps its list and its place, as a
            // `while` over them [lang-core-2]; over a map, or over a list whose
            // items name entities (one gone while it waits would move the ones
            // after it), it is refused.
            let loops = self.list_loops.clone();
            for (looped, map, entities) in loops.into_iter().rev() {
                if map || entities {
                    let what = if map { "a map" } else { "a list of entities" };
                    let why = if map {
                        "loop over its keys, `for k in m.keys { … m[k] … }`, which waits"
                    } else {
                        "an entity gone while it waits would move the items after it"
                    };
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0819",
                            at,
                            format!(
                                "a loop over {what} can't `wait` inside it in this compiler yet: {why}."
                            ),
                        )
                        .label(looped, "the loop")
                        .help("`start` a function that does the waiting, or find the things again after the wait.")
                    }));
                    break;
                }
                if !self.waiting_loops.contains(&looped) {
                    self.waiting_loops.push(looped);
                }
            }
        }
        if self.catch_up && (self.kind == BodyKind::Handler || self.handler_fn) {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0885",
                    at,
                    format!("{what}, and `on catch_up` can't wait: it runs once, as what was away comes back"),
                )
                .help("change the state at once, from `missed` and `away`; to do something over time, `start` a function that waits")
            }));
            return;
        }
        if let Holder::Struct(_) | Holder::Extend(_) | Holder::Free = self.component.holder {
            // A paused call belongs to a component on an entity; a struct's or an
            // extended type's function has none to belong to, nor one at the top of
            // a file [D4].
            let (why, help) = match self.component.holder {
                Holder::Struct(_) => (
                    "a struct's function only computes: it can't wait",
                    "wait in a component's function, and call the struct's from there",
                ),
                Holder::Free => (
                    "a function at the top of a file only computes: it can't wait",
                    "wait in a component's function, and call this one from there",
                ),
                _ => (
                    "a function added with `extend` can't wait in this compiler yet",
                    "wait in a component's function, and call this one from there",
                ),
            };
            self.diags
                .push(Diagnostic::error("P0815", at, format!("{what}, and {why}")).help(help));
        } else if self.in_defer {
            self.report(diag(|| {
                Diagnostic::error("P0805", at, format!("{what}, and a `defer` can't wait"))
                    .help("a `defer` cleans up at once, however its block ends")
            }));
        } else if self.predicted {
            // Designed (examples/scripts/08-grapple/mistakes/q2): the fix takes
            // the wait's statement out.
            self.report(diag(|| Diagnostic::error("P0838", at, "`predicted` code can't `wait`.")
                    .help("If the server disagrees, the player's machine must undo it at once. For something over time, use an engine motion or a timer.")
                    .fix("Remove the wait", self.stmt_node, String::new())));
        } else if (self.timer || self.kind == BodyKind::Handler) && self.component.on_editor() {
            // Editor code never waits [E4, E5]: the editor's check says so at the
            // wait itself (P0951), as it does in an editor's function.
        } else if (self.timer || self.kind == BodyKind::Handler) && self.start_args {
            // A handler or a timer whose own code waits runs as a task [M2, T5]. A
            // started call's arguments are worked out by the run that starts it,
            // before the task exists: nothing there can pause.
            self.report(diag(|| {
                Diagnostic::error(
                    "P0806",
                    at,
                    format!(
                        "{what}, and a started call's arguments are worked out before its task starts: they can't wait"
                    ),
                )
                .help("make the waiting call inside the started function")
            }));
        } else if self.timer && self.component.is(KindClass::PerHandle) {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0806",
                    at,
                    format!("{what}, and a block's timer can't wait in this compiler yet"),
                )
                .help("put the waiting part in a function and `start` it: the task is owned by the block's cell")
            }));
        } else if self.timer || self.kind == BodyKind::Handler {
            // Every other handler or timer whose code waits runs it as a task: one
            // that reaches here waits where its run can't tell it does.
            self.report(diag(|| {
                Diagnostic::error(
                    "P0806",
                    at,
                    format!("{what}, and this run can't pause here"),
                )
                .help("put the waiting part in a function and `start` it, so it runs alongside")
            }));
        } else if self.fails.is_some() {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0807",
                    at,
                    format!("{what}, and a function that can fail can't wait"),
                )
                .help(
                    "its half-done state would be seen: make it check first and wait in its caller",
                )
            }));
        }
    }

    /// An `on every` timer's function [T5], around the handler's code `body`. The
    /// engine keeps when each timer runs next and hands a mod its due timers; the
    /// mod runs this for each and tells the engine how long until the next run.
    /// So: the interval, read once and first, with the component's settings and
    /// vars in reach; and the code, when the host says it runs. It does not for an
    /// interval that is no time above zero, nor for a timer the engine is only
    /// starting. The interval read is the one the engine is answered after the
    /// code: code that changes its own interval is felt at the next run.
    fn timer_run(&mut self, h: ast::Handler<'_>, body: Vec<Stmt>) -> Vec<Stmt> {
        if self.component.is(KindClass::PerHandle) {
            self.block_timer(h);
            return body;
        }
        let Some(written) = h.interval() else {
            if let [word] = h.event().as_slice()
                && word.text == "start"
            {
                return self.start_run(h, body);
            }
            return self.tick_run(h, body);
        };
        let range = written.range();
        let text = crate::items::site_words(written.0);
        let x = self.expr(written, None);
        let interval = if x.ty == Ty::Time || x.ty.is_error() {
            x
        } else if x.ty == Ty::Rate {
            // Designed (examples/scripts/04-tower-defense/mistakes/t1): a rate is how
            // often, and `every` takes how long between.
            let fixed = match written.kind() {
                AK::Name(_) | AK::Field { .. } | AK::Literal(_) | AK::Paren(_) => {
                    format!("1 / {text}")
                }
                _ => format!("1 / ({text})"),
            };
            // With a setting's own default, what that comes to.
            let example = self.blame_setting(&x).and_then(|i| {
                let s = &self.component.settings[i];
                match s.init {
                    Const::Float(bits) if f64::from_bits(bits) > 0.0 => Some(format!(
                        " With {}, that's every {}s.",
                        s.init_text,
                        seconds(1.0 / f64::from_bits(bits))
                    )),
                    _ => None,
                }
            });
            self.report(diag(|| {
                Diagnostic::error(
                    "P0510",
                    range,
                    format!("`every` takes a time, but `{text}` is a rate (per second)."),
                )
                .help(format!(
                    "The time between runs is one over the rate: `every {fixed}`.{}",
                    example.unwrap_or_default()
                ))
                .fix(format!("Use {fixed}"), range, fixed.clone())
            }));
            error_expr(range)
        } else {
            let what = self.a(x.ty);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0510",
                    range,
                    format!("`every` takes a time, but this is {what}."),
                )
                .help("say how long between runs: `on every 0.5s`")
            }));
            error_expr(range)
        };
        let Some(runs) = self.cx.prelude.member(Ty::Entity, "timer_runs") else {
            // A host with no timers: the code is checked, and never run.
            return body;
        };
        let missing = runs
            .target
            .is_none()
            .then(|| "this host has no timers".to_string());
        // The statement is the interval's: a line of the function's own, where the
        // interval is read and a failure reading it is said.
        vec![Stmt::If {
            cond: Expr {
                kind: ExprKind::HostCall {
                    binding: runs.id,
                    receiver: Box::new(Expr {
                        kind: ExprKind::SelfEntity,
                        ty: Ty::Entity,
                        range,
                    }),
                    args: vec![interval],
                    missing,
                },
                ty: Ty::Bool,
                range,
            },
            then: body,
            otherwise: Vec::new(),
            range,
        }]
    }

    /// `on tick`'s run [T5; dec:803]: a timer whose interval is the shortest the
    /// engine keeps, one tick (any time above zero shorter than a tick comes to one).
    fn tick_run(&mut self, h: ast::Handler<'_>, body: Vec<Stmt>) -> Vec<Stmt> {
        let range = h.event_range();
        let Some(runs) = self.cx.prelude.member(Ty::Entity, "timer_runs") else {
            return body;
        };
        let missing = runs
            .target
            .is_none()
            .then(|| "this host has no timers".to_string());
        vec![Stmt::If {
            cond: Expr {
                kind: ExprKind::HostCall {
                    binding: runs.id,
                    receiver: Box::new(Expr {
                        kind: ExprKind::SelfEntity,
                        ty: Ty::Entity,
                        range,
                    }),
                    args: vec![Expr {
                        kind: ExprKind::Float(1e-9f64.to_bits()),
                        ty: Ty::Time,
                        range,
                    }],
                    missing,
                },
                ty: Ty::Bool,
                range,
            },
            then: body,
            otherwise: Vec::new(),
            range,
        }]
    }

    /// `on start`'s run [D5]: its timer's code runs on the engine's starting row
    /// alone, and the timer then waits longer than any world lasts.
    fn start_run(&mut self, h: ast::Handler<'_>, body: Vec<Stmt>) -> Vec<Stmt> {
        let range = h.event_range();
        let Some(starts) = self.cx.prelude.member(Ty::Entity, "timer_starts") else {
            return body;
        };
        let missing = starts
            .target
            .is_none()
            .then(|| "this host has no timers".to_string());
        vec![Stmt::If {
            cond: Expr {
                kind: ExprKind::HostCall {
                    binding: starts.id,
                    receiver: Box::new(Expr {
                        kind: ExprKind::SelfEntity,
                        ty: Ty::Entity,
                        range,
                    }),
                    args: Vec::new(),
                    missing,
                },
                ty: Ty::Bool,
                range,
            },
            then: body,
            otherwise: Vec::new(),
            range,
        }]
    }

    /// A waiting timer's run [T5; dec:806-808]: when the task its code is
    /// (`func`) is not still running, start it and keep it in the hidden var `var`;
    /// otherwise this run skips. The task system lets the var go when the task ends.
    fn timer_start(&mut self, func: usize, var: usize, range: TextRange) -> Vec<Stmt> {
        let task = self.declare("task#", Ty::Task, false, range, None);
        let kept = Ty::opt(Ty::Task);
        let component = self
            .cx
            .components
            .iter()
            .position(|c| std::ptr::eq(c, self.component))
            .unwrap_or(0) as u16;
        let started = Expr {
            kind: ExprKind::Start {
                component,
                func,
                qualified: self.component.fns[func].qualified.clone(),
                args: Vec::new(),
                params: Vec::new(),
            },
            ty: Ty::Task,
            range,
        };
        let value = self.coerce(started, kept);
        vec![Stmt::IfLet {
            local: task,
            value: Expr {
                kind: ExprKind::Var(var),
                ty: kept,
                range,
            },
            with: Vec::new(),
            then: Vec::new(),
            otherwise: vec![Stmt::Assign {
                place: Place::Var(var),
                op: None,
                value,
                range,
            }],
            range,
        }]
    }

    /// A wait site's source text, spaces collapsed and comments left out: what
    /// names it [M4].
    fn site_text(node: &patina_syntax::SyntaxNode) -> String {
        node.descendant_tokens()
            .iter()
            .filter(|t| !t.kind.is_trivia() && t.kind != SyntaxKind::Newline)
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// `wait 7s`, `wait until c`, `wait first { … }` [M2, T6, O4].
    fn wait(
        &mut self,
        w: ast::WaitExpr<'_>,
        expected: Option<Ty>,
        range: TextRange,
        statement: bool,
        handled: bool,
    ) -> Expr {
        let at = w.keyword().map_or(range, |k| k.range);
        self.may_wait(at, "`wait` pauses here");
        // `wait world.fill(area, with: @kind)`: the count it changed, or its failure
        // [B6; world-fill].
        if let ast::WaitKind::For(Some(e)) = w.kind()
            && let AK::Call {
                callee: Some(callee),
                ..
            } = e.kind()
            && matches!(callee.kind(), AK::Field { name: Some(n), .. }
                if matches!(n.text.as_str(), "fill" | "replace" | "revert"))
        {
            return self.fill_wait(e, w, range, handled);
        }
        // `wait mover.arrived`: an event, its values given back [T6; I4c].
        if let ast::WaitKind::For(Some(e)) = w.kind()
            && let Some(found) = self.event_ref(e)
        {
            return self.event_wait(found, w, range);
        }
        if let Some(limit) = w.at_most() {
            // `wait until c, at_most: 2min`: `true` if the condition came true, `false`
            // if time ran out first [T6; dec:509-510]: the race of the two, the
            // condition first, so a tie is the condition's.
            if let ast::WaitKind::Until(c) = w.kind() {
                return self.until_at_most(c, limit, w, range);
            }
            self.report(diag(|| {
                Diagnostic::error(
                    "P0908",
                    limit.range(),
                    "`at_most:` limits a `wait until`: this wait has no time limit of its own",
                )
                .help("race it against a time instead: `wait first { … ; 2min => … }`")
            }));
        }
        let (kind, ty, site) = match w.kind() {
            ast::WaitKind::For(e) => {
                let x = match e {
                    Some(e) => self.expr(e, Some(Ty::Time)),
                    None => error_expr(range),
                };
                if !x.ty.is_error() && x.ty != Ty::Time {
                    self.report(diag(|| Diagnostic::error(
                            "P0808",
                            x.range,
                            format!("`wait` takes a time, but this is {}", self.a(x.ty)),
                        )
                        .help("wait for a time (`wait 7s`), a condition (`wait until done`) or the first of several (`wait first { … }`)")));
                }
                (WaitKind::Time(x), Ty::Unit, Self::site_text(w.syntax()))
            }
            ast::WaitKind::Until(c) => {
                let x = match c {
                    Some(c) => self.expr(c, Some(Ty::Bool)),
                    None => error_expr(range),
                };
                self.expect(&x, Ty::Bool, "the condition");
                (WaitKind::Until(x), Ty::Unit, Self::site_text(w.syntax()))
            }
            ast::WaitKind::First(arms) => {
                let (out, ty, site) = self.wait_first(arms, expected, range, statement);
                (WaitKind::First(out), ty, site)
            }
        };
        Expr {
            kind: ExprKind::Wait(Box::new(Wait { kind, site })),
            ty,
            range,
        }
    }

    /// `wait until c, at_most: t` [T6; dec:509-510]: a race of `until c => true`
    /// and `t => false`, named by what it says.
    fn until_at_most(
        &mut self,
        c: Option<ast::Expr<'_>>,
        limit: ast::Expr<'_>,
        w: ast::WaitExpr<'_>,
        range: TextRange,
    ) -> Expr {
        let cond = match c {
            Some(c) => self.expr(c, Some(Ty::Bool)),
            None => error_expr(range),
        };
        self.expect(&cond, Ty::Bool, "the condition");
        let time = self.expr(limit, Some(Ty::Time));
        if !time.ty.is_error() && time.ty != Ty::Time {
            let what = self.a(time.ty);
            self.report(diag(|| {
                Diagnostic::error(
                    "P0808",
                    time.range,
                    format!("`at_most:` takes a time, but this is {what}"),
                )
                .help("say how long to wait at most: `at_most: 2min`")
            }));
        }
        let gives = |b: bool, at: TextRange| {
            Some(Expr {
                kind: ExprKind::Bool(b),
                ty: Ty::Bool,
                range: at,
            })
        };
        let (cond_at, time_at) = (cond.range, time.range);
        let arms = vec![
            RaceArm {
                trigger: Trigger::Until(cond),
                stmts: Vec::new(),
                value: gives(true, cond_at),
            },
            RaceArm {
                trigger: Trigger::Time(time),
                stmts: Vec::new(),
                value: gives(false, time_at),
            },
        ];
        Expr {
            kind: ExprKind::Wait(Box::new(Wait {
                kind: WaitKind::First(arms),
                site: Self::site_text(w.syntax()),
            })),
            ty: Ty::Bool,
            range,
        }
    }

    /// The arms of `wait first { … }` and what it gives [O4]. Only each arm's trigger
    /// and body are checked from here (call K).
    fn wait_first(
        &mut self,
        arms: Vec<ast::RaceArm<'_>>,
        expected: Option<Ty>,
        range: TextRange,
        statement: bool,
    ) -> (Vec<RaceArm>, Ty, String) {
        let mut out = Vec::new();
        // What each arm waits for, as written: together they name the race, so a
        // race whose arms change is another wait (call C).
        let mut waits_for: Vec<String> = Vec::new();
        let mut value_ty: Option<Ty> = expected;
        for arm in arms {
            let Some(t) = arm.trigger() else { continue };
            let trigger = self.race_trigger(t, arm.is_until());
            waits_for.push(match &trigger {
                Trigger::Call(Expr {
                    kind:
                        ExprKind::Call {
                            waits: Some(site), ..
                        },
                    ..
                }) => site.clone(),
                Trigger::Until(_) => format!("until {}", Self::site_text(t.0)),
                _ => Self::site_text(t.0),
            });
            let mut stmts = Vec::new();
            if statement {
                value_ty = None;
            }
            // A block arm gives its last expression, as a `match`'s does [O2, O4].
            let value = self.arm_body(arm.body(), &mut value_ty, &mut stmts, !statement);
            out.push(RaceArm {
                trigger,
                stmts,
                value,
            });
        }
        let ty = self.race_of(&mut out, expected, range, statement);
        (
            out,
            ty,
            format!("wait first {{ {} }}", waits_for.join(" | ")),
        )
    }

    /// The event `e` names, if it names one [T6; lang-core-3 I4c]:
    /// - the component's own (`opened`), on its own entity;
    /// - a needed component's (`hinge.opened`), on the same entity;
    /// - `arrived` of a `PathFollower` need (`mover.arrived`);
    /// - a component's on an entity value (`foe.Health.died`).
    ///
    /// With the event, what it gives when it comes (its value, a struct of its
    /// values, or nothing). `Err` when it names an event this compiler can't wait
    /// on, said here. `None` when it names no event: `e` is some other value.
    #[allow(clippy::type_complexity)]
    fn event_ref(&mut self, e: ast::Expr<'_>) -> Option<Result<(EventWait, Ty), ()>> {
        let range = e.range();
        let script = |c: &UnitSig, ev: &crate::items::EventDecl, module: &str| {
            let name = format!("{module}:{}.{}", crate::items::snake(&c.name), ev.name);
            let values: Vec<Ty> = ev.params.iter().map(|(_, t)| t).copied().collect();
            let gives = match values.as_slice() {
                [] => Ty::Unit,
                [one] => *one,
                _ => Ty::strukt(crate::ty::StructTy {
                    name: format!("{}.{}", c.name, ev.name),
                    fields: ev.params.clone(),
                    unique: false,
                    host: false,
                }),
            };
            (
                EventWait {
                    on: None,
                    name: name.clone(),
                    decoder: name,
                    values,
                    limit: None,
                },
                gives,
            )
        };
        // Keyed in the namespace the mod keys its events in, as its `emit` raises
        // them [K1].
        let module = self.cx.prelude.key_ns(&self.cx.prelude.module).to_string();
        let (me, comps) = (self.component, self.cx.components);
        let found: Option<(EventWait, Ty, Option<&UnitSig>)> = match e.kind() {
            AK::Name(t) if self.lookup(&t.text).is_none() && me.var(&t.text).is_none() => {
                let c = me;
                let ev = c.events.iter().find(|ev| ev.name == t.text)?;
                let (w, g) = script(c, ev, &module);
                Some((w, g, Some(c)))
            }
            AK::Field {
                base: Some(b),
                name: Some(n),
            } => {
                let need = match b.kind() {
                    AK::Name(t) if self.lookup(&t.text).is_none() => {
                        me.needs.iter().find(|x| x.name == t.text)
                    }
                    _ => None,
                };
                // A placed thing's event (`wait listing.bought`, `let listing:
                // Listing`): a handler hears it (`on listing.bought`), a wait isn't
                // built [O4 closed, the owner's decision 2026-12-04].
                if need.is_none()
                    && let AK::Name(t) = b.kind()
                    && self.lookup(&t.text).is_none()
                    && let Some(s) = me.settings.iter().find(|s| s.name == t.text && s.carries)
                    && let Some((cn, _)) = &s.named
                    && comps
                        .iter()
                        .find(|c| &c.name == cn)
                        .is_some_and(|c| c.events.iter().any(|ev| ev.name == n.text))
                {
                    let (thing, event) = (t.text.clone(), n.text.clone());
                    self.report(diag(|| {
                        Diagnostic::error(
                            "P0820",
                            range,
                            format!("waiting for an event of `{thing}`, a placed thing, isn't built in this compiler"),
                        )
                        .help(format!("hear it with a handler instead: `on {thing}.{event}`, and wait `until` a var it sets"))
                    }));
                    return Some(Err(()));
                }
                match need {
                    // A host part's event (`mover.arrived`): only `arrived` is
                    // waited on in this compiler.
                    Some(need) if crate::items::host_part(self.cx.prelude, &need.component) => {
                        let full = format!("{}.{}", need.component, n.text);
                        self.cx.prelude.event(&full)?;
                        if full != "PathFollower.arrived" {
                            self.report(diag(|| {
                                Diagnostic::error(
                                    "P0820",
                                    range,
                                    format!("waiting for `{full}` isn't built in this compiler: of the host's events, only `PathFollower.arrived` is waited on"),
                                )
                                .help("hear it with a handler instead: `on …`")
                            }));
                            return Some(Err(()));
                        }
                        Some((
                            EventWait {
                                on: None,
                                name: "Entity.path_done".into(),
                                decoder: full,
                                values: Vec::new(),
                                limit: None,
                            },
                            Ty::Unit,
                            None,
                        ))
                    }
                    Some(need) => {
                        let c = comps.iter().find(|c| c.name == need.component)?;
                        let ev = c.events.iter().find(|ev| ev.name == n.text)?;
                        let (w, g) = script(c, ev, &module);
                        Some((w, g, Some(c)))
                    }
                    // `foe.Health.died`: the component's event on an entity value.
                    None => {
                        let AK::Field { name: Some(cn), .. } = b.kind() else {
                            return None;
                        };
                        let c = comps.iter().find(|c| c.name == cn.text)?;
                        let ev = c.events.iter().find(|ev| ev.name == n.text)?;
                        let (mut w, g) = script(c, ev, &module);
                        let x = self.receiver(b);
                        if x.ty.is_error() {
                            return Some(Err(()));
                        }
                        if !matches!(x.ty, Ty::Remote(_)) {
                            return None;
                        }
                        w.on = Some(*x);
                        Some((w, g, Some(c)))
                    }
                }
            }
            _ => None,
        };
        let (w, gives, owner) = found?;
        // Another mod's event is raised under its own key, which a wait doesn't
        // name yet; a block's code has no entity to wait on (PROVISIONAL).
        if let Some(c) = owner
            && c.foreign.is_some()
        {
            let name = c.name.clone();
            self.report(diag(|| {
                Diagnostic::error(
                    "P0820",
                    range,
                    format!("waiting for an event of `{name}`, another mod's component, isn't built in this compiler"),
                )
                .help("hear it with a handler instead: `on …`")
            }));
            return Some(Err(()));
        }
        if me.is(KindClass::PerHandle) {
            self.report(diag(|| {
                Diagnostic::error(
                    "P0820",
                    range,
                    "a block's code can't wait for an event: a block is no entity the event is about",
                )
                .help("hear it with a handler instead: `on …`")
            }));
            return Some(Err(()));
        }
        Some(Ok((w, gives)))
    }

    /// `wait world.fill(area, with: @kind)` [B6; world-fill]: the call checked where
    /// it may stand, handled when the wait is. Its failure must be handled (P0703).
    /// Out of line, so `wait`'s frame stays small (call K).
    #[inline(never)]
    fn fill_wait(
        &mut self,
        e: ast::Expr<'_>,
        w: ast::WaitExpr<'_>,
        range: TextRange,
        handled: bool,
    ) -> Expr {
        self.fill_at = Some(e.range());
        self.handling = true;
        let call = self.expr(e, None);
        self.handling = false;
        self.fill_at = None;
        let target = match &call.kind {
            ExprKind::HostCall { binding, .. } => self
                .cx
                .prelude
                .binding(*binding)
                .and_then(|m| m.target.clone()),
            _ => None,
        };
        let fills = target.as_deref().is_some_and(is_world_edit);
        if !fills {
            // Some other `fill`: a time is wanted, as for any `wait`.
            if !call.ty.is_error() {
                let what = self.a(call.ty);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0808",
                        call.range,
                        format!("`wait` takes a time, but this is {what}"),
                    )
                    .help("wait for a time (`wait 7s`), a condition (`wait until done`) or the first of several (`wait first { … }`)")
                }));
            }
            return error_expr(range);
        }
        // `undo: true`: the edit, to revert; written at the call [TIER-2 A6].
        let ty = if self.undoes(&call) {
            self.cx.prelude.host_ty("Edit").unwrap_or(Ty::Int)
        } else {
            Ty::Int
        };
        let name = match target.as_deref() {
            Some(WORLD_REPLACE) => "world.replace",
            Some(EDIT_REVERT) => "revert",
            _ => "world.fill",
        };
        let out = Expr {
            kind: ExprKind::Wait(Box::new(Wait {
                kind: WaitKind::Fill(Box::new(call)),
                site: Self::site_text(w.syntax()),
            })),
            ty,
            range,
        };
        if !handled {
            self.unhandled(&out, name);
        }
        out
    }

    /// `wait e`, perhaps `at_most: t`: what the event gives, optional when it may not
    /// come (an entity value that can go away, or a time limit), `bool` for an event
    /// with no values [T6; I4c].
    fn event_wait(
        &mut self,
        found: Result<(EventWait, Ty), ()>,
        w: ast::WaitExpr<'_>,
        range: TextRange,
    ) -> Expr {
        let Ok((mut ev, gives)) = found else {
            return error_expr(range);
        };
        if let Some(limit) = w.at_most() {
            let time = self.expr(limit, Some(Ty::Time));
            if !time.ty.is_error() && time.ty != Ty::Time {
                let what = self.a(time.ty);
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0808",
                        time.range,
                        format!("`at_most:` takes a time, but this is {what}"),
                    )
                    .help("say how long to wait at most: `at_most: 2min`")
                }));
            }
            ev.limit = Some(time);
        }
        let may_not_come = ev.on.is_some() || ev.limit.is_some();
        let ty = match (may_not_come, gives) {
            (false, t) => t,
            (true, Ty::Unit) => Ty::Bool,
            (true, t) => Ty::opt(t),
        };
        Expr {
            kind: ExprKind::Wait(Box::new(Wait {
                kind: WaitKind::Event(Box::new(ev)),
                site: Self::site_text(w.syntax()),
            })),
            ty,
            range,
        }
    }

    /// What an arm of `wait first` waits for: a time, `until` a condition, a call
    /// to a function that waits, or an event.
    fn race_trigger(&mut self, t: ast::Expr<'_>, until: bool) -> Trigger {
        if until {
            let x = self.expr(t, Some(Ty::Bool));
            self.expect(&x, Ty::Bool, "the condition");
            return Trigger::Until(x);
        }
        // `foe.died =>`: it wins when the event comes; its values are not given
        // to the arm (PROVISIONAL: no syntax is decided for it) [I4c].
        if let Some(found) = self.event_ref(t) {
            return match found {
                Ok((ev, _)) => Trigger::Event(Box::new(ev)),
                Err(()) => Trigger::Time(error_expr(t.range())),
            };
        }
        let x = self.expr(t, Some(Ty::Time));
        match (&x.kind, x.ty) {
            (_, Ty::Time) => Trigger::Time(x),
            (ExprKind::Call { waits: Some(_), .. }, _) => Trigger::Call(x),
            // Another mod's function that waits: raced as a function of this
            // component that makes the call and waits with it, which a losing arm
            // cancels with the call [X4, M3; lists-seams S5].
            (ExprKind::RemoteCall { waits: Some(_), .. }, _) => {
                let (ty, at) = (x.ty, x.range);
                let mut x = x;
                // The outer call is the wait site; the inner one is only the
                // wrapper's argument (P0811), named again by `remote_starts::make`.
                let (qualified, site) = match &mut x.kind {
                    ExprKind::RemoteCall {
                        qualified, waits, ..
                    } => (qualified.clone(), waits.take()),
                    _ => unreachable!("matched above"),
                };
                Trigger::Call(Expr {
                    kind: ExprKind::Call {
                        component: self.comp_index,
                        func: crate::remote_starts::PENDING,
                        qualified: crate::remote_starts::wrapper_name(
                            &self.component.name,
                            &qualified,
                        ),
                        args: vec![x],
                        fails: None,
                        waits: site,
                    },
                    ty,
                    range: at,
                })
            }
            (_, Ty::Error) => Trigger::Time(x),
            _ => {
                self.report(diag(|| Diagnostic::error(
                    "P0809",
                    x.range,
                    "an arm of `wait first` is a time, `until` a condition, a call to a function that waits, or an event",
                )));
                Trigger::Time(error_expr(x.range))
            }
        }
    }

    /// What a `wait first` with arms `out` gives: a value when every arm does.
    fn race_of(
        &mut self,
        out: &mut [RaceArm],
        expected: Option<Ty>,
        range: TextRange,
        statement: bool,
    ) -> Ty {
        if out.is_empty() {
            self.report(diag(|| {
                Diagnostic::error("P0810", range, "`wait first` needs at least one arm")
            }));
        }
        let gives = !statement
            && out.iter().any(|a| a.value.is_some())
            && out
                .iter()
                .all(|a| a.value.is_some() || arm_leaves(&a.stmts));
        if gives {
            return self.join(out.iter_mut().filter_map(|a| a.value.as_mut()), expected);
        }
        for a in out {
            if let Some(v) = a.value.take() {
                a.stmts.push(Stmt::Expr(v));
            }
        }
        Ty::Unit
    }

    /// An argument naming a case its enum doesn't have: what the parameter takes,
    /// and, when nothing is close, the first case other than the default (writing
    /// the argument out means not wanting the default).
    fn unknown_case_arg(
        &mut self,
        en: u16,
        case: &SyntaxToken,
        pname: &str,
        default: Option<Const>,
    ) {
        let e = &self.cx.prelude.enums[en as usize];
        let name = e.name.clone();
        let def = match default {
            Some(Const::Enum(_, i)) => Some(i as usize),
            _ => None,
        };
        let listed: Vec<String> = e
            .cases
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if Some(i) == def {
                    format!("`.{c}` (the default)")
                } else {
                    format!("`.{c}`")
                }
            })
            .collect();
        let pick = closest(&case.text, e.cases.iter().map(String::as_str))
            .map(str::to_string)
            .or_else(|| {
                e.cases
                    .iter()
                    .enumerate()
                    .find(|(i, _)| Some(*i) != def)
                    .map(|(_, c)| c.clone())
            });
        let extra = if name == "Style" {
            ", or one this experience added in the UI editor"
        } else {
            ""
        };
        let list = match listed.as_slice() {
            [rest @ .., last] if !rest.is_empty() && extra.is_empty() => {
                format!("{}, or {last}", rest.join(", "))
            }
            all => all.join(", "),
        };
        let mut d = Diagnostic::error(
            "P0207",
            case.range,
            format!("`{name}` has no `{}`.", case.text),
        )
        .help(format!("`{pname}:` takes a {name}: {list}{extra}."));
        if let Some(c) = pick {
            d = d.fix(
                format!("Change to .{c}"),
                TextRange::new(case.range.start.saturating_sub(1), case.range.end),
                format!(".{c}"),
            );
        }
        self.diags.push(d);
    }

    /// A text literal with no `{…}`: the text itself, read as the lexer reads it
    /// (`ast::string_parts`), so the checker cannot disagree with it about an escape
    /// (call L) [C11]. Text with `{…}` where a value stands is a [`ast::TextLit`]
    /// ([`Self::text_node`]); one here is in code nested too deep to read, which the
    /// parser reported.
    fn text_lit(&mut self, t: &SyntaxToken, expected: Option<Ty>, range: TextRange) -> Expr {
        // Where a `text?` or a `string?` is wanted, the literal is the one inside
        // (lang-core-1: an optional var may hold text).
        let expected = text_wanted(expected);
        let pieces = ast::string_parts(t);
        if pieces
            .iter()
            .any(|p| matches!(p, ast::StrPart::Interp { .. }))
        {
            return error_expr(range);
        }
        plain_text(pieces, expected, range)
    }

    /// Text with `{…}` in it [C11; FL C33]: its pieces as the lexer reads them, and
    /// each `{…}`'s code from the tree, checked as any expression a level deeper. What
    /// the pieces make is built in functions of their own (call K).
    fn text_node(&mut self, lit: ast::TextLit<'_>, expected: Option<Ty>, range: TextRange) -> Expr {
        let expected = text_wanted(expected);
        let string = expected == Some(Ty::Str);
        let pieces = lit.parts();
        let mut parts = Vec::with_capacity(pieces.len());
        for p in pieces {
            match p {
                ast::TextPart::Lit(s) => parts.push(InterpPart::Lit(s)),
                ast::TextPart::Interp { value: Some(e), .. } => {
                    let x = Box::new(self.expr(e, None));
                    let shown = self.shown(x, string);
                    // A quantity in text for each reader: its number, written for
                    // the reader, then its unit as the language writes it, never
                    // converted [C11; the owner's decision, 2026-12-04].
                    let unit = (self.cx.prelude.text_per_reader && !string)
                        .then(|| unit_words(shown.ty))
                        .flatten();
                    parts.push(InterpPart::Value(shown));
                    if let Some(unit) = unit {
                        parts.push(InterpPart::Lit(unit.to_string()));
                    }
                }
                // `{}` or code that doesn't read: the parser said so.
                ast::TextPart::Interp { value: None, .. } => {}
            }
        }
        text_of(parts, expected, range)
    }

    /// A value as it stands in text: an int or text as it is, an enum's case by
    /// its name; in a `string`, a data record's trait value by its struct's name
    /// (`"{task.kind}"` is `"Collect"`), the value's identity in the data's own form
    /// [rung 13, after stage 6].
    #[inline(never)]
    fn shown(&mut self, x: Box<Expr>, string: bool) -> Expr {
        // Text for each reader [C11; screens-text-1]: a float, a time (a span), a
        // moment and an action's binding are written on the reader's machine; text
        // is never taken into a `string`.
        let per_reader = self.cx.prelude.text_per_reader && !string;
        let action = self.cx.prelude.asset_type("action");
        match x.ty {
            Ty::Text if string && self.cx.prelude.text_per_reader => {
                let range = x.range;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0328",
                        range,
                        "text is words in each player's own language, so it doesn't go into a `string`",
                    )
                    .help("make the whole of it text: `let line: text = \"…\"`")
                }));
                *x
            }
            Ty::Int | Ty::Str | Ty::Text | Ty::Error => *x,
            Ty::Float | Ty::Time | Ty::Moment if per_reader => *x,
            // A quantity: its number in its own unit, for the reader, and the unit's
            // words after it ([`unit_words`]) [C11; the owner's decision, 2026-12-04].
            Ty::Distance | Ty::Speed | Ty::Acceleration | Ty::Rate if per_reader => *x,
            t if per_reader && Some(t) == action => *x,
            // An angle in whole degrees with `°`: `90°` [rung 16]. Words, in text too.
            Ty::Angle => angle_shown(x, true),
            // A moment as its date and time in UTC, a time of day as `20:00`: the
            // same for every reader [A8; dec:1871]. Words, in text too.
            Ty::Moment | Ty::TimeOfDay => {
                let range = x.range;
                let op = if x.ty == Ty::Moment {
                    StrOp::MomentText
                } else {
                    StrOp::ClockText
                };
                Expr {
                    kind: ExprKind::StrOp {
                        op,
                        s: x,
                        arg: None,
                    },
                    ty: Ty::Str,
                    range,
                }
            }
            Ty::Trait(_) if string => {
                let range = x.range;
                Expr {
                    kind: ExprKind::TraitName(x),
                    ty: Ty::Str,
                    range,
                }
            }
            Ty::Trait(_) => {
                let range = x.range;
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0328",
                        range,
                        "a struct's name is no words for players: it goes in a `string`, not in text",
                    )
                    .help("as in `let kind: string = \"{task.kind}\"`")
                }));
                *x
            }
            // A case by its name: words in a string; in text for each reader, the
            // name's own message, translated too [C11; screens-text-1].
            Ty::Enum(_) => {
                let range = x.range;
                Expr {
                    kind: ExprKind::EnumName(x),
                    ty: if per_reader { Ty::Text } else { Ty::Str },
                    range,
                }
            }
            other => {
                let what = self.a(other);
                // A bool is never shown in text, for any reader: the code chooses
                // the words [C11; the owner's decision, 2026-12-04]. Without text
                // for each reader (an older engine), a number or a quantity waits
                // on it [M7]: an int it can show; a quantity as a whole number of
                // its unit.
                let help = match other {
                    Ty::Bool => {
                        "a yes or no is never shown in text, so each reader reads words the mod chose (the owner's decision of 2026-12-04, decisions.md): choose them with the value, `if x { \"open\" } else { \"shut\" }`"
                    }
                    Ty::Float if self.cx.prelude.text_per_reader => {
                        "a string's words are the same for every reader: make it an int first, `{round(x)}`, or the whole of it text"
                    }
                    Ty::Float => "make it an int first: `{round(x)}`",
                    Ty::Time => "make it a whole number of seconds first: `{round(x / 1s)}`",
                    Ty::Distance => "make it a whole number of metres first: `{round(x / 1m)}`",
                    Ty::Speed => {
                        "make it a whole number of metres a second first: `{round(x / 1m/s)}`"
                    }
                    Ty::Acceleration => {
                        "make it a whole number of metres a second squared first: `{round(x / 1m/s/s)}`"
                    }
                    Ty::Spin => {
                        "make it a whole number of degrees a second first: `{round(x / 1deg/s)}`"
                    }
                    Ty::Rate => "make it a whole number a second first: `{round(x * 1s)}`",
                    _ => "show the parts of it that text takes",
                };
                self.report(diag(|| {
                    Diagnostic::error(
                        "P0328",
                        x.range,
                        if self.cx.prelude.text_per_reader && !string {
                            format!(
                                "text shows ints, floats, times, distances, speeds, accelerations, rates, strings, text, enum cases, angles, moments, times of day and actions, but this is {what}"
                            )
                        } else {
                            format!(
                                "text shows ints, strings, enum cases, angles, moments and times of day in this compiler, but this is {what}"
                            )
                        },
                    )
                    .help(help)
                }));
                *x
            }
        }
    }

    /// One error per unfiltered `Entity` parameter used for what only players have.
    fn player_only_errors(&mut self, event: &str) {
        let mut seen: Vec<LocalId> = Vec::new();
        for (id, _, _) in &self.player_only {
            if !seen.contains(id) {
                seen.push(*id);
            }
        }
        for id in seen {
            let local = &self.locals[id.0 as usize];
            let mut uses: Vec<(bool, String)> = Vec::new();
            for (x, m, called) in &self.player_only {
                if *x == id && !uses.iter().any(|(_, u)| u == m) {
                    uses.push((*called, m.clone()));
                }
            }
            // Calls first, then fields.
            uses.sort_by_key(|(called, _)| !*called);
            let named: Vec<String> = uses
                .iter()
                .map(|(_, m)| format!("`{}.{m}`", local.name))
                .collect();
            let list = match named.as_slice() {
                [one] => one.clone(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
                [] => continue,
            };
            let thing = noun(&self.component.name);
            let verb = format!("{event}s");
            self.report(diag(|| Diagnostic::error(
                    "P0505",
                    local.range,
                    format!(
                        "`{}` could be any entity, but this block calls {list}, which only players have.",
                        local.name
                    ),
                )
                .help(format!(
                    "Add `: Player` so this block only runs when a player {verb} the {thing}."
                ))
                .fix(
                    "Add : Player",
                    TextRange::empty(local.range.end),
                    ": Player".to_string(),
                )));
        }
    }
}

/// The first statement of a handler that hears a placed thing's event
/// ([`crate::items::HandlerSig::source`]): leave, unless the thing that raised it is
/// the one this entity's setting points at. `from` is the handler's first
/// parameter, the raiser's lasting id.
pub fn source_filter(comp: &UnitSig, setting: usize, from: LocalId, range: TextRange) -> Stmt {
    let at = TextRange::empty(range.start);
    Stmt::If {
        cond: Expr {
            kind: ExprKind::Binary(
                BinOp::Ne,
                Box::new(Expr {
                    kind: ExprKind::Local(from),
                    ty: Ty::Int,
                    range: at,
                }),
                Box::new(Expr {
                    kind: ExprKind::Setting(setting),
                    ty: comp.settings[setting].ty,
                    range: at,
                }),
            ),
            ty: Ty::Bool,
            range: at,
        },
        then: vec![Stmt::Return {
            value: None,
            range: at,
        }],
        otherwise: Vec::new(),
        range: at,
    }
}

/// A condition turned round, as source: what is true exactly when `e` is not. With
/// how tightly the result binds (3 `||`, 4 `&&`, 5 a comparison, 9 anything that
/// stands alone), so a part is put in brackets only where it must be.
///
/// A count is never below zero, so "more than none" turns into "none":
/// `world.count(Enemy) > 0` is `world.count(Enemy) == 0`.
fn not_text(e: ast::Expr<'_>) -> (String, u8) {
    let words = |x: ast::Expr<'_>| x.0.text().trim().to_string();
    let within = |(text, power): (String, u8), needs: u8| {
        if power < needs {
            format!("({text})")
        } else {
            text
        }
    };
    match e.kind() {
        AK::Paren(Some(inner)) => not_text(inner),
        AK::Prefix {
            op,
            operand: Some(x),
        } if op.text == "!" => (words(x), 9),
        AK::Binary {
            lhs: Some(a),
            op,
            rhs: Some(b),
        } => {
            let turned = match op.text.as_str() {
                "&&" => {
                    return (
                        format!("{} || {}", within(not_text(a), 3), within(not_text(b), 3)),
                        3,
                    );
                }
                "||" => {
                    return (
                        format!("{} && {}", within(not_text(a), 4), within(not_text(b), 4)),
                        4,
                    );
                }
                ">" if words(b) == "0" && is_count(a) => "==",
                ">" => "<=",
                "<" => ">=",
                ">=" => "<",
                "<=" => ">",
                "==" => "!=",
                "!=" => "==",
                _ => return (format!("!({})", words(e)), 9),
            };
            (format!("{} {turned} {}", words(a), words(b)), 5)
        }
        AK::Name(_) | AK::Field { .. } | AK::Call { .. } => (format!("!{}", words(e)), 9),
        _ => (format!("!({})", words(e)), 9),
    }
}

/// Whether `e` is written as a count: `world.count(X)`, or something's `.count`.
fn is_count(e: ast::Expr<'_>) -> bool {
    match e.kind() {
        AK::Field { name: Some(n), .. } => n.text == "count",
        AK::Call {
            callee: Some(c), ..
        } => matches!(c.kind(), AK::Field { name: Some(n), .. } if n.text == "count"),
        _ => false,
    }
}

/// Whether a turn of a loop with code `body` may pause: a `wait` in it, or a call
/// of a function that waits (the mod's, or a dependency's) [M8].
fn waits_in(body: &[Stmt]) -> bool {
    let mut waits = false;
    crate::thir::walk(body, &mut |n| {
        if let Node::Expr(e) = n
            && matches!(
                &e.kind,
                ExprKind::Wait(_)
                    | ExprKind::Call { waits: Some(_), .. }
                    | ExprKind::RemoteCall { waits: Some(_), .. }
            )
        {
            waits = true;
        }
        !waits
    });
    waits
}

/// A number of seconds as a message writes it: `0.5`, `2`, `0.333`.
fn seconds(s: f64) -> String {
    let text = format!("{s:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() {
        "0".into()
    } else {
        text.into()
    }
}

/// The unit a plain number is offered where a quantity of type `want` is wanted.
/// The quick fix of a brush's world edit (P0946), from the call as written: the
/// stroke's function that replaces it and the edits to its arguments.
/// `world.set_block(p, to: b)` is `edit.set(p, block: b)`; `world.break_block(p)` is
/// `edit.clear(p)`, which has no `drops:` (a stroke's clear leaves nothing behind).
fn brush_edit_fix(target: &str, args: &[ast::Arg<'_>]) -> (&'static str, Vec<crate::diag::Edit>) {
    let mut edits = Vec::new();
    if target == "guest:world.set_block" {
        for l in args
            .iter()
            .filter_map(|a| a.label())
            .filter(|l| l.text == "to")
        {
            edits.push(crate::diag::Edit {
                range: l.range,
                insert: "block".to_string(),
                file: None,
            });
        }
        return ("edit.set", edits);
    }
    for (i, a) in args.iter().enumerate().skip(1) {
        let drops = match a.label() {
            Some(l) => l.text == "drops",
            None => i == 1,
        };
        if drops {
            edits.push(crate::diag::Edit {
                range: TextRange::new(args[i - 1].range().end, a.range().end),
                insert: String::new(),
                file: None,
            });
        }
    }
    ("edit.clear", edits)
}

/// The maths functions [P7], called by their bare names.
pub const MATHS_NAMES: [&str; 11] = [
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "exp", "ln", "pow", "sqrt",
];

/// One of a quantity's unit, as a value to divide by: `1m`, or `(1m * 1m)` of a
/// squared distance.
fn one_of(ty: Ty) -> String {
    match ty.squared_of() {
        Some(of) => format!("(1{0} * 1{0})", unit_of(of)),
        None => format!("1{}", unit_of(ty)),
    }
}

fn unit_of(want: Ty) -> &'static str {
    match want {
        Ty::Angle => "deg",
        Ty::Distance => "m",
        Ty::Speed => "m/s",
        Ty::Acceleration => "m/s/s",
        Ty::Spin => "deg/s",
        Ty::Rate => "/s",
        _ => "s",
    }
}

/// An int as the float of the same value: a whole number literal as that float,
/// anything else converted when it runs [B8].
fn to_float(e: Box<Expr>) -> Box<Expr> {
    let range = e.range;
    let kind = match e.kind {
        ExprKind::Int(n) => ExprKind::Float((n as f64).to_bits()),
        _ => ExprKind::ToFloat(e),
    };
    Box::new(Expr {
        kind,
        ty: Ty::Float,
        range,
    })
}

/// The type the left side of `op` is checked against.
/// Whether `e` is a whole-number literal as written (`7`, `3_600`).
fn a_literal_int(e: ast::Expr<'_>) -> bool {
    matches!(e.kind(), AK::Literal(t) if t.kind == SyntaxKind::Int)
}

fn left_wants(op: BinOp) -> Option<Ty> {
    matches!(op, BinOp::And | BinOp::Or).then_some(Ty::Bool)
}

/// `a op b` as a value of type `ty`.
fn binary_of(op: BinOp, a: Box<Expr>, b: Box<Expr>, ty: Ty, range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::Binary(op, a, b),
        ty,
        range,
    }
}

/// Field `index` (of type `ty`) of the struct value `base`.
fn field_of(base: Box<Expr>, index: usize, ty: Ty, range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::Field { base, index },
        ty,
        range,
    }
}

/// How many a list holds: `things.count`.
/// Where a map that is asked is: a `var` local's, or any other value read
/// [lang-core-2].
fn map_home(m: Box<Expr>) -> MapHome {
    match m.kind {
        ExprKind::Local(id) => MapHome::Local(id),
        _ => MapHome::Value(m),
    }
}

/// What `sort_by` can put in order: a number, a quantity, a moment or a string
/// [lang-core-2].
fn sortable(ty: Ty) -> bool {
    ty == Ty::Int || ty.is_floating() || matches!(ty, Ty::Moment | Ty::Str | Ty::Error)
}

fn count_of(list: Box<Expr>, range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::Count(list),
        ty: Ty::Int,
        range,
    }
}

/// The entity a thing is on: `thing.entity` [X3].
fn thing_entity(thing: Box<Expr>, range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::ThingEntity(thing),
        ty: Ty::Entity,
        range,
    }
}

/// What client code reads of item `c` the local player holds (`me.Wand`): its synced
/// vars, in their order, as a struct named after the item [items-1, R12.3].
pub fn held_view(c: &crate::items::UnitSig) -> Ty {
    Ty::strukt(crate::ty::StructTy {
        name: c.name.clone(),
        fields: c
            .vars
            .iter()
            .filter(|v| v.audience != crate::items::Audience::Server)
            .map(|v| (v.name.clone(), v.ty))
            .collect(),
        unique: false,
        host: false,
    })
}

/// Component `ci` on the entity `receiver`: `player.CoinPurse` [C2].
/// The statement a trait a `with` names wraps its code in: `if let <hidden> =
/// <entity>.<Trait>? { body } else { otherwise }` [X3; trait-remainders].
/// A loop's body over `local`, run only for an item that carries each of `with`
/// [M8]: the body itself when there is nothing to test.
fn filtered(
    local: LocalId,
    ty: Ty,
    with: Vec<String>,
    body: Vec<Stmt>,
    range: TextRange,
) -> Vec<Stmt> {
    if with.is_empty() {
        return body;
    }
    let value = Expr {
        kind: ExprKind::Local(local),
        ty,
        range,
    };
    vec![Stmt::If {
        cond: Expr {
            kind: ExprKind::Has {
                value: Box::new(value),
                with,
            },
            ty: Ty::Bool,
            range,
        },
        then: body,
        otherwise: Vec::new(),
        range,
    }]
}

/// A loop's body run only for an item that offers each trait its filter names, the
/// thing on it bound in that trait's local ([`Cx::loop_traits`]) [M8, X3].
fn offered(
    item: LocalId,
    ty: Ty,
    traits: impl DoubleEndedIterator<Item = (LocalId, u16)>,
    body: Vec<Stmt>,
    range: TextRange,
) -> Vec<Stmt> {
    traits.rev().fold(body, |body, (hidden, t)| {
        vec![with_trait_stmt(
            item,
            ty,
            hidden,
            t,
            body,
            Vec::new(),
            range,
        )]
    })
}

fn with_trait_stmt(
    entity: LocalId,
    ty: Ty,
    hidden: LocalId,
    t: u16,
    body: Vec<Stmt>,
    otherwise: Vec<Stmt>,
    range: TextRange,
) -> Stmt {
    let on = Expr {
        kind: ExprKind::Local(entity),
        ty,
        range,
    };
    Stmt::IfLet {
        local: hidden,
        value: Expr {
            kind: ExprKind::ThingOn(Box::new(on), t),
            ty: Ty::opt(Ty::Thing(t)),
            range,
        },
        with: Vec::new(),
        then: body,
        otherwise,
        range,
    }
}

/// `value?.…` once its member is checked: `then` (which reads `local`) when the
/// value is there. It gives nothing for a call that gives nothing, else an optional
/// of what `then` gives, not wrapped again when that is optional itself [F1, F11].
fn chain_of(value: Expr, local: LocalId, then: Expr, range: TextRange) -> Expr {
    let ty = match then.ty {
        Ty::Error => return error_expr(range),
        Ty::Unit => Ty::Unit,
        t @ Ty::Opt(_) => t,
        t => Ty::opt(t),
    };
    Expr {
        kind: ExprKind::OptChain {
            value: Box::new(value),
            local,
            then: Box::new(then),
        },
        ty,
        range,
    }
}

fn remote_of(receiver: Box<Expr>, ci: u16, range: TextRange) -> Expr {
    Expr {
        kind: body_of(*receiver, Ty::Entity).kind,
        ty: Ty::Remote(ci),
        range,
    }
}

/// An enum value's case name, as players read it: `winner.name`.
fn enum_name_of(value: Box<Expr>, range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::EnumName(value),
        ty: Ty::Text,
        range,
    }
}

/// `first`, then `rest`: a holder's function takes the value it is called on first.
fn put_first(rest: &mut Vec<Expr>, first: Box<Expr>) {
    rest.insert(0, *first);
}

/// A constant as an expression: a parameter's default.
fn const_expr(c: &Const, ty: Ty, range: TextRange) -> Expr {
    let kind = match c {
        Const::Int(n) => ExprKind::Int(*n),
        Const::Bool(b) => ExprKind::Bool(*b),
        Const::Str(s) => ExprKind::Str(s.clone()),
        Const::Float(b) => ExprKind::Float(*b),
        Const::Asset(s) => ExprKind::Asset(s.clone()),
        Const::Enum(e, i) => ExprKind::EnumCase(*e, *i),
        // A case with its values, each in the case's order [Q45].
        Const::Case(i, values) => ExprKind::CaseValue {
            case: *i,
            args: match ty.inner().unwrap_or(ty) {
                Ty::Payload(p) => values
                    .iter()
                    .zip(p.cases.get(usize::from(*i)).map_or(&[][..], |c| &c.1[..]))
                    .map(|(v, (_, t))| const_expr(v, *t, range))
                    .collect(),
                _ => Vec::new(),
            },
        },
        // (No parameter's default is a map, a list or a struct.)
        Const::Part(_) | Const::None | Const::Empty | Const::List(_) | Const::Struct(_) => {
            ExprKind::None
        }
    };
    Expr { kind, ty, range }
}

/// A `Player` where an `Entity` is wanted is its body; a placed thing or a team, the
/// entity its lasting id names.
fn body_of(e: Expr, want: Ty) -> Expr {
    if matches!(e.ty, Ty::Host(h) if h.repr == crate::ty::Repr::Placed) && want == Ty::Entity {
        let range = e.range;
        return Expr {
            kind: ExprKind::PlacedEntity(Box::new(e)),
            ty: Ty::Entity,
            range,
        };
    }
    if e.ty == Ty::Player && want == Ty::Entity {
        let range = e.range;
        return Expr {
            kind: ExprKind::BodyOf(Box::new(e)),
            ty: Ty::Entity,
            range,
        };
    }
    e
}

/// A component's name as words: `CoinPurse` is "coin purse", `Effects` "effects".
fn noun_words(component: &str) -> String {
    let mut out = String::new();
    for (i, c) in component.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push(' ');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// What a component is, for messages: its name's last word (`LockedDoor` is a door).
fn noun(component: &str) -> String {
    let start = component
        .char_indices()
        .filter(|(_, c)| c.is_ascii_uppercase())
        .map(|(i, _)| i)
        .next_back()
        .unwrap_or(0);
    component[start..].to_ascii_lowercase()
}

/// A statement's range without its line end: from its first token to its last.
fn statement_range(node: &patina_syntax::SyntaxNode) -> TextRange {
    let mut first = None;
    let mut last = None;
    fn walk(
        n: &patina_syntax::SyntaxNode,
        first: &mut Option<TextRange>,
        last: &mut Option<TextRange>,
    ) {
        for c in &n.children {
            match c {
                patina_syntax::SyntaxElement::Node(x) => walk(x, first, last),
                patina_syntax::SyntaxElement::Token(t) => {
                    if t.kind.is_trivia() || t.kind == SyntaxKind::Newline || t.text == ";" {
                        continue;
                    }
                    if first.is_none() {
                        *first = Some(t.range);
                    }
                    *last = Some(t.range);
                }
            }
        }
    }
    walk(node, &mut first, &mut last);
    match (first, last) {
        (Some(a), Some(b)) => a.cover(b),
        _ => node.range,
    }
}

/// Whether a block ends with a bare expression: its value, where it is used as one.
fn ends_in_value(b: ast::Block<'_>) -> bool {
    b.stmts()
        .last()
        .is_some_and(|s| matches!(s, AS::Expr(e) if e.expr().is_some()))
}

/// Whether a holder's functions compute only: a struct's, and those an `extend`
/// adds to a struct [A4].
/// An angle in text: its whole degrees, rounded to the nearest, then `°` (`90°`)
/// [decided under the owner's delegation, 2026-11-18].
#[inline(never)]
fn angle_shown(x: Box<Expr>, string: bool) -> Expr {
    let range = x.range;
    let degrees = Expr {
        kind: ExprKind::Binary(
            BinOp::Mul,
            x,
            Box::new(Expr {
                kind: ExprKind::Float((180.0 / std::f64::consts::PI).to_bits()),
                ty: Ty::Float,
                range,
            }),
        ),
        ty: Ty::Float,
        range,
    };
    let whole = Expr {
        kind: ExprKind::ToInt(crate::thir::RoundMode::Nearest, Box::new(degrees)),
        ty: Ty::Int,
        range,
    };
    Expr {
        kind: ExprKind::Interp(vec![
            crate::thir::InterpPart::Value(whole),
            crate::thir::InterpPart::Lit("°".into()),
        ]),
        ty: if string { Ty::Str } else { Ty::Text },
        range,
    }
}

/// The directions `.up` names, one metre long [E5].
const DIRECTIONS: &[&str] = &["up", "down", "north", "south", "east", "west"];

fn computes_only(holder: Holder) -> bool {
    matches!(holder, Holder::Struct(_) | Holder::Extend(Ty::Struct(_)))
}

/// A way out of a task that doesn't say how it went: a bare `return`, or the end
/// of its body [H4].
fn task_way_out(name: &str, at: TextRange) -> Diagnostic {
    Diagnostic::error(
        "P0493",
        at,
        format!("`{name}` is a task: every way out says how it went."),
    )
    .help("Return `.done` or `.failed`, so the brain knows whether to carry on or choose again.")
}

/// What a text literal is checked as: where a `text?` or a `string?` is wanted, the
/// one inside (lang-core-1: an optional var may hold text).
fn text_wanted(expected: Option<Ty>) -> Option<Ty> {
    expected.map(|t| match t.inner() {
        Some(inner @ (Ty::Text | Ty::Str)) => inner,
        _ => t,
    })
}

/// Text with no `{…}` in it: the text itself.
fn plain_text(pieces: Vec<ast::StrPart<'_>>, expected: Option<Ty>, range: TextRange) -> Expr {
    let text = pieces
        .into_iter()
        .map(|p| match p {
            ast::StrPart::Text(s) => s,
            ast::StrPart::Interp { .. } => String::new(),
        })
        .collect();
    Expr {
        kind: ExprKind::Str(text),
        // Where text is expected, a literal is text [C11].
        ty: if expected == Some(Ty::Text) {
            Ty::Text
        } else {
            Ty::Str
        },
        range,
    }
}

/// Text made of pieces.
/// The words after a quantity shown in text for each reader: its unit's symbol, as
/// the language writes it (`m`, `m/s`), an acceleration's as `m/s²`; `None` for any
/// other value. A quantity is shown as its number in this unit, never converted to
/// the reader's units; to show it in another, divide and write that unit's words:
/// `"{far / 1cm} cm"` [C11; the owner's decision, 2026-12-04; the unit's symbol and
/// the space before it decided under the owner's delegation, 2026-12-04].
pub fn unit_words(ty: Ty) -> Option<&'static str> {
    Some(match ty {
        Ty::Distance => " m",
        Ty::Speed => " m/s",
        Ty::Acceleration => " m/s²",
        Ty::Rate => "/s",
        _ => return None,
    })
}

fn text_of(parts: Vec<InterpPart>, expected: Option<Ty>, range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::Interp(parts),
        ty: if expected == Some(Ty::Str) {
            Ty::Str
        } else {
            Ty::Text
        },
        range,
    }
}

/// Whether running `stmts` never falls off their end: on every path the last thing
/// done gives back a value or fails [O2]. An `if` with an `else` (or an `if let`)
/// whose branches both do, and a `match` whose arms all do, count.
fn leaves(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return { value: Some(_), .. } | Stmt::Fail { .. }) => true,
        Some(
            Stmt::If {
                then, otherwise, ..
            }
            | Stmt::IfLet {
                then, otherwise, ..
            },
        ) => leaves(then) && leaves(otherwise),
        Some(Stmt::Expr(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        })) => !arms.is_empty() && arms.iter().all(|a| a.value.is_none() && leaves(&a.stmts)),
        _ => false,
    }
}

/// Whether an arm that gives no value leaves the body instead (`=> return`).
fn arm_leaves(stmts: &[Stmt]) -> bool {
    matches!(stmts.last(), Some(Stmt::Return { .. } | Stmt::Fail { .. }))
}

/// What an `upgrade` may do [O5]: compute and set this component's vars. It runs
/// with no world (the engine calls it in `pure` mode), so it can't call functions,
/// emit, wait, start, fail or touch amounts, and it sets only the vars a saved copy
/// carries as plain values or an enum's case (versioning-2: the engine's E2).
fn upgrade_rules(body: &[Stmt], comp: &UnitSig, diags: &mut Vec<Diagnostic>) {
    fn refuse(diags: &mut Vec<Diagnostic>, range: TextRange, what: &str) {
        diags.push(
            Diagnostic::error("P0966", range, format!("an upgrade can't {what}")).help(
                "an upgrade runs once per saved copy, without the world: it reads `old` and the settings, computes, and sets this component's vars",
            ),
        );
    }
    // Everything the body does, wherever it stands in it: each thing an upgrade
    // can't do is refused once, at the outermost place it is written.
    crate::thir::walk(body, &mut |node| {
        let (range, what) = match node {
            Node::Expr(e) => match &e.kind {
                ExprKind::HostCall { .. }
                | ExprKind::RemoteCall { .. }
                | ExprKind::ScriptCall { .. }
                | ExprKind::AddComponent { .. }
                | ExprKind::OptChain { .. } => (e.range, "call the host"),
                ExprKind::Call { .. } => (e.range, "call the component's functions"),
                ExprKind::Start { .. } => (e.range, "start a task"),
                ExprKind::Wait(_) => (e.range, "wait"),
                ExprKind::Mint { .. }
                | ExprKind::AmountVar { .. }
                | ExprKind::AmountHeld { .. } => (e.range, "move amounts"),
                ExprKind::SelfEntity
                | ExprKind::Need(_)
                | ExprKind::BodyOf(_)
                | ExprKind::PlacedEntity(_) => (e.range, "reach the entity"),
                // What is in the world, and its seed, are the world's [O5].
                ExprKind::Query { .. } => (e.range, "reach the world"),
                ExprKind::Random { .. } | ExprKind::RandomIn(_) | ExprKind::ListDraw { .. } => {
                    (e.range, "draw from the world's seed")
                }
                _ => return true,
            },
            Node::Stmt(s) => match s {
                Stmt::Return {
                    value: Some(_),
                    range,
                } => (*range, "give back a value"),
                Stmt::Emit { range, .. } => (*range, "emit events"),
                Stmt::Fail { range, .. } => (*range, "fail"),
                Stmt::Defer { range, .. } => (*range, "defer"),
                Stmt::Server { range, .. } => (*range, "have a `server { }` block"),
                _ => return true,
            },
        };
        refuse(diags, range, what);
        false
    });
    // Only vars a saved copy carries as plain values, or an enum's case, can be set.
    fn sets(list: &[Stmt], comp: &UnitSig, diags: &mut Vec<Diagnostic>) {
        for s in list {
            match s {
                Stmt::Assign {
                    place: Place::Var(i),
                    range,
                    ..
                } => {
                    let v = &comp.vars[*i];
                    let plain = matches!(
                        v.ty,
                        Ty::Int
                            | Ty::Float
                            | Ty::Time
                            | Ty::Angle
                            | Ty::Distance
                            | Ty::Bool
                            | Ty::Str
                            | Ty::Text
                            | Ty::Enum(_)
                    );
                    if !plain {
                        diags.push(
                            Diagnostic::error(
                                "P0967",
                                *range,
                                format!(
                                    "an upgrade can't set `{}`: it sets ints, floats, times, angles, bools, text and enum cases",
                                    v.name
                                ),
                            )
                            .help(format!(
                                "`{}` keeps its saved value by name (or a `was` name), else starts at its starting value",
                                v.name
                            )),
                        );
                    }
                }
                Stmt::If {
                    then, otherwise, ..
                }
                | Stmt::IfLet {
                    then, otherwise, ..
                } => {
                    sets(then, comp, diags);
                    sets(otherwise, comp, diags);
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => sets(body, comp, diags),
                _ => {}
            }
        }
    }
    sets(body, comp, diags);
}

/// s2's words: `edit` in a brush's `cell`, or its `mask` [E3, E4; brush-mask].
fn cell_edit(at: TextRange, mask: bool) -> Diagnostic {
    let message = if mask {
        "`mask` only works things out: return whether the brush paints here instead."
    } else {
        "`cell` only works things out: return the new block instead."
    };
    Diagnostic::error("P0947", at, message).help(
        "It runs on thousands of cells at once, in any order, so it can't change anything itself.",
    )
}

impl Cx<'_> {
    /// P0449 at `at`: member `member` of a dependency's type `owner` (a struct's
    /// field, a trait's function), which its mod marks `deprecated("…")` [X6]. The
    /// mod's own types are never marked: only a dependency's surface is read for
    /// marks.
    #[inline(never)]
    fn deprecated_member(&mut self, owner: &str, member: &str, at: TextRange) {
        let Some(why) = self.cx.prelude.deprecated.get(&format!("{owner}.{member}")) else {
            return;
        };
        let Some(module) = self.cx.prelude.origins.get(owner) else {
            return;
        };
        let (why, module) = (why.clone(), module.clone());
        self.report(diag(|| deprecated_use(at, member, &module, &why)));
    }
}

/// P0449: a use of what a dependency marks `deprecated("why")` [X6; crossmod-1 I].
pub fn deprecated_use(at: TextRange, name: &str, module: &str, why: &str) -> Diagnostic {
    let d = Diagnostic::warning(
        "P0449",
        at,
        format!("`{name}` is deprecated in `{module}`: it goes in that mod's next major version"),
    );
    if why.is_empty() {
        d
    } else {
        d.help(why.to_string())
    }
}

/// A label's words given as a text value: its key, where only words can go
/// (screens-text-1 ask E6) [C11].
#[inline(never)]
fn label_key(checked: &mut [Expr]) {
    let Some(w) = checked.first_mut().filter(|w| w.ty == Ty::Text) else {
        return;
    };
    let at = w.range;
    let words = std::mem::replace(w, error_expr(at));
    *w = Expr {
        kind: ExprKind::StrOp {
            op: StrOp::TextKey,
            s: Box::new(words),
            arg: None,
        },
        ty: Ty::Str,
        range: at,
    };
}

/// A trait an `if let`'s `with` names on the entity it binds (`if let e: Entity with
/// Freezable = x`): the entity's local, its type, the hidden local holding the thing on
/// it that offers the trait, and the trait [X3; trait-remainders].
type TraitBound = (LocalId, Ty, LocalId, u16);

/// `x == none`'s two sides, `none` written first here: whether a value that may be
/// `none` is there.
fn is_none_check(none: &Expr, x: &Expr) -> bool {
    matches!(none.kind, ExprKind::None) && matches!(x.ty, Ty::Opt(_))
}

/// `reason == .gone`: a case that carries no values, written out, compared with a
/// value of its enum whose other cases may carry some. The two are the same when
/// the value is that case, so only the case is compared [A3].
fn is_bare_case(case: &Expr, x: &Expr) -> bool {
    let ExprKind::CaseValue { case: c, args } = &case.kind else {
        return false;
    };
    let Ty::Payload(p) = case.ty else {
        return false;
    };
    args.is_empty()
        && x.ty == case.ty
        && p.cases
            .get(*c as usize)
            .is_some_and(|(_, fields)| fields.is_empty())
}
