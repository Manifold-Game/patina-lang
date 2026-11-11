//! Checking one body: names resolve (locals, parameters, the component's members, the
//! host), types are inferred from values and enforced, and the result is a
//! [`TypedBody`]. Inference is local and bidirectional: an expected type is pushed down
//! where it is known (a string literal is `text` where text is expected [C11]; a bare
//! `0` takes the unit the context wants [D18]).

use patina_syntax::ast::{self, Else, ElseExpr, ExprKind as AK, Stmt as AS};
use patina_syntax::{SyntaxKind, SyntaxToken, TextRange};

use crate::diag::Diagnostic;
use crate::items::{Assets, ComponentSig, Const, HandlerParam, ItemCx, asset, closest, literal};
use crate::prelude::{HostPrelude, MemberKind};
use crate::thir::{BinOp, BodyKind, Expr, ExprKind, Local, LocalId, Place, Stmt, TypedBody, UnOp};
use crate::ty::{Names, Ty};

pub struct Checked {
    pub body: TypedBody,
    pub diagnostics: Vec<Diagnostic>,
}

/// What a body is checked against: the mod's components, the host and the assets.
#[derive(Clone, Copy)]
pub struct CheckCx<'a> {
    pub components: &'a [ComponentSig],
    pub prelude: &'a HostPrelude,
    pub assets: &'a Assets,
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
}

/// The body to check: a handler or a function of component `component`.
pub enum BodySyntax<'a> {
    Handler(usize, ast::Handler<'a>),
    Fn(usize, ast::FnMember<'a>),
}

/// Check handler `handler` of component `component` (an index into `cx.components`).
pub fn check_body(cx: CheckCx<'_>, component: usize, body: BodySyntax<'_>) -> Checked {
    let comp = &cx.components[component];
    let mut c = Cx {
        cx,
        component: comp,
        comp_index: component as u16,
        locals: Vec::new(),
        inits: Vec::new(),
        scopes: vec![Vec::new()],
        diags: Vec::new(),
        player_only: Vec::new(),
        ret: Ty::Unit,
        kind: BodyKind::Handler,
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
            c.kind = BodyKind::Fn;
            (
                &sig.params,
                f.body(),
                f.keyword().map(|k| k.range.start),
                f.range(),
                sig.qualified.clone(),
                String::new(),
            )
        }
    };
    let mut params = Vec::new();
    for p in params_sig {
        let id = c.declare(&p.name, p.ty, false, p.name_range, None);
        params.push(id);
    }
    let stmts = match block {
        Some(b) => c.block(b),
        None => Vec::new(),
    };
    if c.kind == BodyKind::Fn && c.ret != Ty::Unit && !c.ret.is_error() {
        let ends = matches!(stmts.last(), Some(Stmt::Return { value: Some(_), .. }));
        if !ends {
            let at = block.map_or(syntax_range, |b| TextRange::empty(b.range().end - 1));
            let want = c.ret.a_named(&cx);
            c.diags.push(
                Diagnostic::error("P0319", at, format!("this function must give back {want}"))
                    .help("end it with `return` and the value"),
            );
        }
    }
    if c.kind == BodyKind::Handler {
        c.player_only_errors(&event);
    }
    let header_start = keyword.unwrap_or(syntax_range.start);
    let header_end = block.map_or(syntax_range.end, |b| b.range().start);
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
            stmts,
            range: block.map_or(syntax_range, |b| b.range()),
            header: TextRange::new(header_start, header_end.max(header_start)),
        },
        diagnostics: c.diags,
    }
}

/// The old entry point: check handler `handler` of `component`, alone in its mod.
pub fn check_handler(
    component: &ComponentSig,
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
    check_body(
        CheckCx {
            components,
            prelude,
            assets: &assets,
        },
        0,
        BodySyntax::Handler(i, syntax),
    )
}

struct Cx<'a> {
    cx: CheckCx<'a>,
    component: &'a ComponentSig,
    comp_index: u16,
    locals: Vec<Local>,
    /// Each local's starting value, for tracing a value back to a setting.
    inits: Vec<Option<Expr>>,
    scopes: Vec<Vec<(String, LocalId)>>,
    diags: Vec<Diagnostic>,
    /// Uses of members only players have on an unfiltered `Entity` parameter: the
    /// parameter, the member and whether it was called.
    player_only: Vec<(LocalId, String, bool)>,
    ret: Ty,
    kind: BodyKind,
}

fn error_expr(range: TextRange) -> Expr {
    Expr {
        kind: ExprKind::Error,
        ty: Ty::Error,
        range,
    }
}

impl Cx<'_> {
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

    fn lookup(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.iter().rev().find(|(n, _)| n == name).map(|(_, id)| *id))
    }

    fn a(&self, ty: Ty) -> String {
        ty.a_named(&self.cx)
    }

    fn block(&mut self, b: ast::Block<'_>) -> Vec<Stmt> {
        self.scopes.push(Vec::new());
        let mut out = Vec::new();
        for s in b.stmts() {
            if let Some(st) = self.stmt(s) {
                out.push(st);
            }
        }
        self.scopes.pop();
        out
    }

    fn stmt(&mut self, s: AS<'_>) -> Option<Stmt> {
        let range = statement_range(s.syntax());
        match s {
            AS::Let(l) => {
                let name = l.name()?;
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
                    self.diags.push(Diagnostic::error(
                        "P0303",
                        init.range,
                        "this gives no value to keep",
                    ));
                }
                if let Some(member) = self.component.member_range(&name.text) {
                    self.diags.push(
                        Diagnostic::error(
                            "P0202",
                            name.range,
                            format!(
                                "`{}` already belongs to `{}`.",
                                name.text, self.component.name
                            ),
                        )
                        .label(member, "the member")
                        .help("A local can't reuse a member's name, so it's always clear which one you mean: rename the local."),
                    );
                }
                let local = self.declare(
                    &name.text,
                    ty,
                    l.keyword() == "var",
                    name.range,
                    Some(init.clone()),
                );
                Some(Stmt::Let { local, init, range })
            }
            AS::Assign(a) => {
                let place_expr = a.place()?;
                let op_tok = a.op()?;
                let op = match op_tok.text.as_str() {
                    "=" => None,
                    "+=" => Some(BinOp::Add),
                    "-=" => Some(BinOp::Sub),
                    "*=" => Some(BinOp::Mul),
                    "/=" => {
                        self.diags.push(
                            Diagnostic::error(
                                "P0304",
                                op_tok.range,
                                "`/=` divides exactly, which gives a float, and an int can't hold one",
                            )
                            .help("for whole-number division, write `x = x div n`"),
                        );
                        return None;
                    }
                    _ => return None,
                };
                let (place, place_ty, place_name) = self.place(place_expr)?;
                let value = self.expr(a.value()?, Some(place_ty));
                match op {
                    None => {
                        self.expect(&value, place_ty, &format!("`{place_name}`"));
                    }
                    Some(_) => {
                        if !place_ty.is_error() && place_ty != Ty::Int {
                            self.diags.push(Diagnostic::error(
                                "P0305",
                                op_tok.range,
                                format!(
                                    "`{}` works on ints, but `{place_name}` is {}",
                                    op_tok.text,
                                    self.a(place_ty)
                                ),
                            ));
                        } else if !value.ty.fits(Ty::Int) {
                            let what = self.a(value.ty);
                            self.diags.push(
                                Diagnostic::error(
                                    "P0306",
                                    value.range,
                                    format!(
                                        "`{place_name}` is an int, so `{}` needs an int, but this is {what}",
                                        op_tok.text,
                                    ),
                                )
                                .label(place_expr.range(), format!("`{place_name}` is an int")),
                            );
                        }
                    }
                }
                Some(Stmt::Assign {
                    place,
                    op,
                    value,
                    range,
                })
            }
            AS::If(i) => Some(self.if_stmt(i)),
            AS::Emit(e) => {
                let name = e.name()?;
                match self.component.event(&name.text) {
                    Some((i, _)) => Some(Stmt::Emit { event: i, range }),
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
            AS::Return(r) => {
                let value = r.value().map(|v| self.expr(v, Some(self.ret)));
                match (&value, self.kind) {
                    (Some(e), BodyKind::Handler) => {
                        self.diags.push(
                            Diagnostic::error("P0307", e.range, "a handler gives nothing back")
                                .help("write `return` alone"),
                        );
                    }
                    (Some(e), BodyKind::Fn) => {
                        if self.ret == Ty::Unit {
                            self.diags.push(
                                Diagnostic::error(
                                    "P0307",
                                    e.range,
                                    "this function gives nothing back",
                                )
                                .help("write `return` alone, or say what it gives: `-> int`"),
                            );
                        } else {
                            let ret = self.ret;
                            self.expect(e, ret, "the value given back");
                        }
                    }
                    (None, BodyKind::Fn) if self.ret != Ty::Unit && !self.ret.is_error() => {
                        let want = self.a(self.ret);
                        self.diags.push(Diagnostic::error(
                            "P0319",
                            range,
                            format!("this function must give back {want}"),
                        ));
                    }
                    _ => {}
                }
                Some(Stmt::Return { value, range })
            }
            AS::Expr(e) => {
                let e = self.expr(e.expr()?, None);
                if !matches!(
                    e.kind,
                    ExprKind::HostCall { .. } | ExprKind::Call { .. } | ExprKind::Error
                ) {
                    self.diags.push(
                        Diagnostic::error("P0308", e.range, "this value is never used")
                            .help("a line on its own must do something, such as call a function"),
                    );
                }
                Some(Stmt::Expr(e))
            }
            AS::Error(_) => None,
        }
    }

    fn if_stmt(&mut self, i: ast::IfStmt<'_>) -> Stmt {
        let range = statement_range(i.0);
        let cond = match i.cond() {
            Some(c) => self.expr(c, Some(Ty::Bool)),
            None => error_expr(range),
        };
        self.expect(&cond, Ty::Bool, "the condition");
        let then = i.then_block().map(|b| self.block(b)).unwrap_or_default();
        let otherwise = match i.else_branch() {
            Some(Else::Block(b)) => self.block(b),
            Some(Else::If(nested)) => vec![self.if_stmt(nested)],
            None => Vec::new(),
        };
        Stmt::If {
            cond,
            then,
            otherwise,
            range,
        }
    }

    /// A branch used as a value: its statements, then its last expression's value.
    fn value_block(&mut self, b: ast::Block<'_>, expected: Option<Ty>) -> (Vec<Stmt>, Expr) {
        self.scopes.push(Vec::new());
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
            if let Some(st) = self.stmt(*s) {
                out.push(st);
            }
        }
        self.scopes.pop();
        let value = value.unwrap_or_else(|| {
            let at = TextRange::empty(b.range().end.saturating_sub(1));
            self.diags.push(
                Diagnostic::error("P0320", at, "this branch gives no value")
                    .help("an `if` used as a value gives each branch's last expression"),
            );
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
                self.diags.push(
                    Diagnostic::error("P0321", range, "an `if` used as a value needs an `else`")
                        .help("say what it gives when the condition is false"),
                );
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

    /// The type both branches give, a bare `0` taking the other's unit.
    fn unify(&mut self, a: &mut Expr, b: &mut Expr) -> Ty {
        if a.ty.is_error() || b.ty.is_error() {
            return Ty::Error;
        }
        if a.ty == b.ty {
            return a.ty;
        }
        if a.ty.fits(b.ty) {
            return b.ty;
        }
        if b.ty.fits(a.ty) {
            return a.ty;
        }
        if self.coerce_zero(b, a.ty) {
            return a.ty;
        }
        if self.coerce_zero(a, b.ty) {
            return b.ty;
        }
        let (x, y) = (self.a(a.ty), self.a(b.ty));
        self.diags.push(
            Diagnostic::error(
                "P0322",
                b.range,
                format!("the branches give different types: {x} and {y}"),
            )
            .label(a.range, "the first branch's"),
        );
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

    fn type_ref(&mut self, t: ast::TypeRef<'_>) -> Option<Ty> {
        let n = t.name()?;
        match self.cx.prelude.ty(&n.text) {
            Some(ty) => Some(ty),
            None => {
                self.diags.push(Diagnostic::error(
                    "P0201",
                    n.range,
                    format!("there is no type `{}`", n.text),
                ));
                Some(Ty::Error)
            }
        }
    }

    /// An assignable place: its id, type and name.
    fn place(&mut self, e: ast::Expr<'_>) -> Option<(Place, Ty, String)> {
        match e.kind() {
            AK::Name(t) => {
                if let Some(id) = self.lookup(&t.text) {
                    let local = &self.locals[id.0 as usize];
                    if !local.mutable {
                        let decl = local.range;
                        self.diags.push(
                            Diagnostic::error(
                                "P0309",
                                t.range,
                                format!("`{}` can't change: only a `var` can", t.text),
                            )
                            .label(decl, "declared here")
                            .help("declare a local with `var` to change it later"),
                        );
                    }
                    let ty = self.locals[id.0 as usize].ty;
                    return Some((Place::Local(id), ty, t.text.clone()));
                }
                if let Some((i, v)) = self.component.var(&t.text) {
                    return Some((Place::Var(i), v.ty, t.text.clone()));
                }
                if let Some((_, s)) = self.component.setting(&t.text) {
                    self.diags.push(
                        Diagnostic::error(
                            "P0323",
                            t.range,
                            format!(
                                "`{}` is a setting: code reads it but can't change it",
                                t.text
                            ),
                        )
                        .label(s.name_range, "the setting")
                        .help("make it a `var` if it changes while the game runs"),
                    );
                    return None;
                }
                self.unknown_name(t);
                None
            }
            _ => {
                self.diags.push(Diagnostic::error(
                    "P0310",
                    e.range(),
                    "only a local or a member can be assigned to",
                ));
                None
            }
        }
    }

    fn unknown_name(&mut self, t: &SyntaxToken) {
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

    /// Report when `e` doesn't fit `want`.
    fn expect(&mut self, e: &Expr, want: Ty, what: &str) {
        if e.ty.fits(want) {
            return;
        }
        if want.is_quantity() && matches!(e.ty, Ty::Int | Ty::Float) {
            if let Some(i) = self.blame_setting(e) {
                let s = &self.component.settings[i];
                if s.plain_number {
                    let unit = if want == Ty::Angle { "deg" } else { "s" };
                    let noun = if want == Ty::Angle {
                        "an angle"
                    } else {
                        "a time"
                    };
                    let fixed = format!("{}{unit}", s.init_text);
                    self.diags.push(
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
                        ),
                    );
                    return;
                }
            }
            if matches!(e.kind, ExprKind::Int(_) | ExprKind::Float(_)) {
                let unit = if want == Ty::Angle { "deg" } else { "s" };
                let text = match e.kind {
                    ExprKind::Int(n) => n.to_string(),
                    ExprKind::Float(b) => f64::from_bits(b).to_string(),
                    _ => String::new(),
                };
                let fixed = format!("{text}{unit}");
                self.diags.push(
                    Diagnostic::error(
                        "P0324",
                        e.range,
                        format!(
                            "{what} must be {}, but `{text}` is a plain number.",
                            self.a(want)
                        ),
                    )
                    .help(format!("Only `0` works without a unit. Write `{fixed}`."))
                    .fix(format!("Change to {fixed}"), e.range, fixed.clone()),
                );
                return;
            }
        }
        let (w, h) = (self.a(want), self.a(e.ty));
        self.diags.push(Diagnostic::error(
            "P0301",
            e.range,
            format!("{what} must be {w}, but this is {h}"),
        ));
    }

    fn expr(&mut self, e: ast::Expr<'_>, expected: Option<Ty>) -> Expr {
        let mut out = self.expr_inner(e, expected);
        if let Some(want) = expected
            && !out.ty.fits(want)
        {
            self.coerce_zero(&mut out, want);
        }
        out
    }

    fn expr_inner(&mut self, e: ast::Expr<'_>, expected: Option<Ty>) -> Expr {
        let range = e.range();
        match e.kind() {
            AK::Literal(t) if t.kind == SyntaxKind::Asset => {
                let icx = ItemCx {
                    prelude: self.cx.prelude,
                    assets: self.cx.assets,
                    src: "",
                };
                match asset(t, &icx, &mut self.diags) {
                    Some((Const::Asset(key), ty)) => Expr {
                        kind: ExprKind::Asset(key),
                        ty,
                        range,
                    },
                    _ => error_expr(range),
                }
            }
            AK::Literal(t) => match literal(t, &mut self.diags) {
                Some((Const::Int(n), _)) => Expr {
                    kind: ExprKind::Int(n),
                    ty: Ty::Int,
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
                Some((Const::Str(s), _)) => Expr {
                    kind: ExprKind::Str(s),
                    // Where text is expected, a literal is text [C11].
                    ty: if expected == Some(Ty::Text) {
                        Ty::Text
                    } else {
                        Ty::Str
                    },
                    range,
                },
                _ => error_expr(range),
            },
            AK::Name(t) => self.name(t, range),
            AK::Paren(inner) => match inner {
                Some(i) => self.expr(i, expected),
                None => error_expr(range),
            },
            AK::If(i) => self.if_expr(i, expected),
            AK::Prefix { op, operand } => {
                let Some(operand) = operand else {
                    return error_expr(range);
                };
                match op.text.as_str() {
                    "-" => {
                        let x = self.expr(
                            operand,
                            expected.filter(|t| t.is_floating()).or(Some(Ty::Int)),
                        );
                        let ty = if x.ty.is_floating() { x.ty } else { Ty::Int };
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
            AK::Binary { lhs, op, rhs } => {
                let (Some(lhs), Some(rhs)) = (lhs, rhs) else {
                    return error_expr(range);
                };
                let Some(bop) = BinOp::parse(&op.text) else {
                    return error_expr(range);
                };
                self.binary(bop, lhs, rhs, op.range, range)
            }
            AK::Field { base, name } => {
                let (Some(b), Some(n)) = (base, name) else {
                    return error_expr(range);
                };
                // `Axis.yaw`: an enum case.
                if let AK::Name(t) = b.kind()
                    && self.lookup(&t.text).is_none()
                    && let Some(Ty::Enum(id)) = self.cx.prelude.ty(&t.text)
                {
                    return self.enum_case(id, n, range);
                }
                let receiver = self.expr(b, None);
                self.member(receiver, n, None, range)
            }
            AK::Call { callee, args } => self.call(callee, &args, range),
            AK::Missing => error_expr(range),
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

    fn name(&mut self, t: &SyntaxToken, range: TextRange) -> Expr {
        if let Some(id) = self.lookup(&t.text) {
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
                ty: v.ty,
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
                None => {
                    let known = self.cx.components.iter().map(|c| c.name.as_str());
                    let mut d = Diagnostic::error(
                        "P0210",
                        n.component_range,
                        format!("there is no component `{}`", n.component),
                    );
                    if let Some(c) = closest(&n.component, known) {
                        d = d.help(format!("did you mean `{c}`?"));
                    }
                    self.diags.push(d);
                    error_expr(range)
                }
            };
        }
        if t.text == "entity" {
            return Expr {
                kind: ExprKind::SelfEntity,
                ty: Ty::Entity,
                range,
            };
        }
        if t.text == "self" {
            self.diags.push(
                Diagnostic::error("P0204", t.range, "members are used by their bare name").help(
                    "write `clicks`, not `self.clicks`: `self` only passes the whole component",
                ),
            );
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

    /// `receiver.name`, called with `args` when `call` is given.
    fn member(
        &mut self,
        receiver: Expr,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        if receiver.ty.is_error() {
            for a in call.unwrap_or_default() {
                if let Some(v) = a.value() {
                    self.expr(v, None);
                }
            }
            return error_expr(range);
        }
        // A needed component's function: `hinge.toggle()`.
        if let Ty::Component(ci) = receiver.ty {
            return self.component_call(ci, n, call, range);
        }
        let member = self.cx.prelude.member(receiver.ty, &n.text).cloned();
        let Some(member) = member else {
            // Something only players have, on a parameter that could be any entity.
            if let Some(id) = self.unfiltered_param(&receiver)
                && self.cx.prelude.member(Ty::Player, &n.text).is_some()
            {
                self.player_only.push((id, n.text.clone(), call.is_some()));
                for a in call.unwrap_or_default() {
                    if let Some(v) = a.value() {
                        self.expr(v, None);
                    }
                }
                return error_expr(range);
            }
            let known: Vec<String> = self
                .cx
                .prelude
                .members_of(receiver.ty)
                .map(|m| m.name.clone())
                .collect();
            let what = self.a(receiver.ty);
            let (code, msg) = if call.is_some() {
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
            for a in call.unwrap_or_default() {
                if let Some(v) = a.value() {
                    self.expr(v, None);
                }
            }
            return error_expr(range);
        };
        match (member.kind, call) {
            (MemberKind::Let, Some(_)) => {
                self.diags.push(Diagnostic::error(
                    "P0211",
                    n.range,
                    format!(
                        "`{}` is a value, not a function: leave out the `( )`",
                        n.text
                    ),
                ));
                error_expr(range)
            }
            (MemberKind::Fn, None) => {
                self.diags.push(Diagnostic::error(
                    "P0212",
                    n.range,
                    format!("`{}` is a function: call it with `( )`", n.text),
                ));
                error_expr(range)
            }
            (MemberKind::Let, None) => {
                let missing = self.missing(&member, n.range);
                Expr {
                    kind: ExprKind::HostCall {
                        binding: member.id,
                        receiver: Box::new(body_of(receiver, member.receiver)),
                        args: Vec::new(),
                        missing,
                    },
                    ty: member.result,
                    range,
                }
            }
            (MemberKind::Fn, Some(args)) => {
                let names: Vec<(String, Ty)> = member
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.ty))
                    .collect();
                let checked = self.args(&member.name, &names, args, range);
                let missing = self.missing(&member, n.range);
                Expr {
                    kind: ExprKind::HostCall {
                        binding: member.id,
                        receiver: Box::new(body_of(receiver, member.receiver)),
                        args: checked,
                        missing,
                    },
                    ty: member.result,
                    range,
                }
            }
        }
    }

    /// A host member with no target on this host: a warning now, a failed run when it
    /// is called.
    fn missing(&mut self, member: &crate::prelude::HostMember, at: TextRange) -> Option<String> {
        if member.target.is_some() {
            return None;
        }
        let reason = format!("`{}` isn't available on this host yet", member.name);
        self.diags.push(
            Diagnostic::warning("P0905", at, format!("{reason}: calling it fails the run"))
                .help(member.doc.clone()),
        );
        Some(reason)
    }

    fn component_call(
        &mut self,
        ci: u16,
        n: &SyntaxToken,
        call: Option<&[ast::Arg<'_>]>,
        range: TextRange,
    ) -> Expr {
        let comp = &self.cx.components[ci as usize];
        let Some(args) = call else {
            self.diags.push(Diagnostic::error(
                "P0213",
                n.range,
                format!(
                    "another component's state is changed only through its functions: call one of `{}`'s",
                    comp.name
                ),
            ));
            return error_expr(range);
        };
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
            for a in args {
                if let Some(v) = a.value() {
                    self.expr(v, None);
                }
            }
            return error_expr(range);
        };
        if !f.public && ci != self.comp_index {
            self.diags.push(
                Diagnostic::error(
                    "P0214",
                    n.range,
                    format!("`{}` is private to `{}`", n.text, comp.name),
                )
                .label(f.name_range, "declared here")
                .help("mark it `pub fn` so other components can call it"),
            );
        }
        let names: Vec<(String, Ty)> = f.params.iter().map(|p| (p.name.clone(), p.ty)).collect();
        let (qualified, ret, fname) = (f.qualified.clone(), f.ret, f.name.clone());
        let checked = self.args(&fname, &names, args, range);
        Expr {
            kind: ExprKind::Call {
                component: ci,
                func: fi,
                qualified,
                args: checked,
            },
            ty: ret,
            range,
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
        let mut checked = Vec::new();
        for (i, (pname, want)) in params.iter().enumerate() {
            let want = *want;
            let Some(arg) = args.get(i) else {
                self.diags.push(Diagnostic::error(
                    "P0313",
                    TextRange::empty(range.end.saturating_sub(1)),
                    format!("`{fname}` needs its `{pname}`"),
                ));
                checked.push(error_expr(range));
                continue;
            };
            match (i, arg.label()) {
                (0, Some(l)) => self.diags.push(
                    Diagnostic::error("P0314", l.range, "the first argument has no label")
                        .help("functions are named so their first argument is obvious"),
                ),
                (i, None) if i > 0 => self.diags.push(Diagnostic::error(
                    "P0315",
                    arg.range(),
                    format!("label this argument `{pname}:`"),
                )),
                (_, Some(l)) if i > 0 && l.text != *pname => self.diags.push(Diagnostic::error(
                    "P0316",
                    l.range,
                    format!(
                        "`{fname}` has no `{}:`; this argument is `{pname}:`",
                        l.text
                    ),
                )),
                _ => {}
            }
            let Some(v) = arg.value() else {
                checked.push(error_expr(arg.range()));
                continue;
            };
            let e = self.expr(v, Some(want));
            let e = body_of(e, want);
            if e.ty == Ty::Str && want == Ty::Text {
                self.diags.push(
                    Diagnostic::error(
                        "P0317",
                        e.range,
                        "players read this, so it must be text, but this is a string",
                    )
                    .help("a `string` is internal and never translated; write the words as a text literal here"),
                );
            } else {
                self.expect(&e, want, &format!("`{fname}`'s `{pname}`"));
            }
            checked.push(e);
        }
        for extra in args.iter().skip(params.len()) {
            self.diags.push(Diagnostic::error(
                "P0318",
                extra.range(),
                format!("`{fname}` takes {} argument(s)", params.len()),
            ));
        }
        checked
    }

    fn call(
        &mut self,
        callee: Option<ast::Expr<'_>>,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let Some(callee) = callee else {
            return error_expr(range);
        };
        match callee.kind() {
            AK::Field {
                base: Some(base),
                name: Some(name),
            } => {
                let receiver = self.expr(base, None);
                self.member(receiver, name, Some(args), range)
            }
            AK::Name(t) => {
                // The component's own function, else a function of its entity
                // (`play_sound(…)` plays from the entity) [decisions: calls default
                // sensibly].
                if self.component.func(&t.text).is_some() {
                    return self.component_call(self.comp_index, t, Some(args), range);
                }
                if self.cx.prelude.member(Ty::Entity, &t.text).is_some() {
                    let receiver = Expr {
                        kind: ExprKind::SelfEntity,
                        ty: Ty::Entity,
                        range: t.range,
                    };
                    return self.member(receiver, t, Some(args), range);
                }
                let mut known: Vec<&str> =
                    self.component.fns.iter().map(|f| f.name.as_str()).collect();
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
                for a in args {
                    if let Some(v) = a.value() {
                        self.expr(v, None);
                    }
                }
                error_expr(range)
            }
            _ => {
                self.diags.push(Diagnostic::error(
                    "P0904",
                    callee.range(),
                    "only named functions can be called in this compiler",
                ));
                error_expr(range)
            }
        }
    }

    fn binary(
        &mut self,
        op: BinOp,
        lhs: ast::Expr<'_>,
        rhs: ast::Expr<'_>,
        op_range: TextRange,
        range: TextRange,
    ) -> Expr {
        match op {
            BinOp::And | BinOp::Or => {
                let a = self.expr(lhs, Some(Ty::Bool));
                let b = self.expr(rhs, Some(Ty::Bool));
                for side in [&a, &b] {
                    if !side.ty.fits(Ty::Bool) {
                        let what = self.a(side.ty);
                        self.diags.push(
                            Diagnostic::error(
                                "P0311",
                                side.range,
                                format!("`{}` works on bools, but this is {what}", op.symbol()),
                            )
                            .label(op_range, "the operator"),
                        );
                    }
                }
                return Expr {
                    kind: ExprKind::Binary(op, Box::new(a), Box::new(b)),
                    ty: Ty::Bool,
                    range,
                };
            }
            BinOp::Eq | BinOp::Ne => {
                let a = self.expr(lhs, None);
                let mut b = self.expr(rhs, Some(a.ty));
                let mut a = a;
                let ok = a.ty.fits(b.ty) || b.ty.fits(a.ty) || {
                    self.coerce_zero(&mut b, a.ty) || self.coerce_zero(&mut a, b.ty)
                };
                let comparable = matches!(
                    a.ty,
                    Ty::Int
                        | Ty::Bool
                        | Ty::Str
                        | Ty::Float
                        | Ty::Angle
                        | Ty::Time
                        | Ty::Enum(_)
                        | Ty::Error
                );
                if !ok {
                    let (x, y) = (self.a(b.ty), self.a(a.ty));
                    self.diags.push(
                        Diagnostic::error(
                            "P0312",
                            b.range,
                            format!("`{}` compares like with like, but this is {x} and the other side is {y}", op.symbol()),
                        )
                        .label(op_range, "the comparison"),
                    );
                } else if !comparable {
                    let what = a.ty.name(&self.cx);
                    self.diags.push(Diagnostic::error(
                        "P0903",
                        op_range,
                        format!("comparing {what}s isn't supported by this compiler yet"),
                    ));
                }
                return Expr {
                    kind: ExprKind::Binary(op, Box::new(a), Box::new(b)),
                    ty: Ty::Bool,
                    range,
                };
            }
            _ => {}
        }
        // Arithmetic and ordering: ints with ints, floats and quantities with their own
        // kind (a quantity scales by a plain float).
        let mut a = self.expr(lhs, None);
        let want_b = if a.ty.is_floating() {
            Some(a.ty)
        } else {
            Some(Ty::Int)
        };
        let mut b = self.expr(rhs, if op == BinOp::Mul { None } else { want_b });
        if a.ty.is_error() || b.ty.is_error() {
            let ty = match op {
                BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Ty::Bool,
                _ => Ty::Error,
            };
            return Expr {
                kind: ExprKind::Binary(op, Box::new(a), Box::new(b)),
                ty,
                range,
            };
        }
        if a.ty.is_floating() && b.ty == Ty::Int {
            self.coerce_zero(&mut b, if op == BinOp::Mul { Ty::Float } else { a.ty });
        } else if b.ty.is_floating() && a.ty == Ty::Int {
            self.coerce_zero(&mut a, if op == BinOp::Mul { Ty::Float } else { b.ty });
        }
        if op == BinOp::FDiv && !(a.ty.is_floating() && b.ty.is_floating()) {
            self.diags.push(
                Diagnostic::error(
                    "P0304",
                    op_range,
                    "`/` divides exactly, which gives a float; on ints use `div`",
                )
                .help("for whole-number division, use `div` (`7 div 2` is 3)")
                .fix("use `div`", op_range, "div"),
            );
            return error_expr(range);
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
            (x, y, BinOp::FDiv) if x == y && x.is_quantity() => Some(Ty::Float),
            _ => None,
        };
        let Some(ty) = result else {
            let (x, y) = (self.a(a.ty), self.a(b.ty));
            self.diags.push(
                Diagnostic::error(
                    "P0311",
                    b.range,
                    format!("`{}` doesn't work on {x} and {y}", op.symbol()),
                )
                .label(op_range, "the operator"),
            );
            return error_expr(range);
        };
        if matches!(op, BinOp::Div | BinOp::Rem) && ty != Ty::Int {
            self.diags.push(Diagnostic::error(
                "P0311",
                op_range,
                format!("`{}` works on ints", op.symbol()),
            ));
            return error_expr(range);
        }
        Expr {
            kind: ExprKind::Binary(op, Box::new(a), Box::new(b)),
            ty,
            range,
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
            self.diags.push(
                Diagnostic::error(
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
                ),
            );
        }
    }
}

/// A `Player` where an `Entity` is wanted is its body.
fn body_of(e: Expr, want: Ty) -> Expr {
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
