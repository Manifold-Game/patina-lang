//! Checking one body: names resolve (locals, parameters, the component's members, the
//! host), types are inferred from values and enforced, and the result is a
//! [`TypedBody`]. Inference is local and bidirectional: an expected type is pushed down
//! where it is known (a string literal is `text` where text is expected [C11]).

use patina_host::{Prelude, SurfaceTy};
use patina_syntax::ast::{self, Else, ExprKind as AK, Stmt as AS};
use patina_syntax::{SyntaxKind, TextRange};

use crate::diag::Diagnostic;
use crate::items::{ComponentSig, Const, HandlerSig, closest, literal};
use crate::thir::{BinOp, Expr, ExprKind, Local, LocalId, Place, Stmt, TypedBody, UnOp};
use crate::ty::Ty;

pub struct Checked {
    pub body: TypedBody,
    pub diagnostics: Vec<Diagnostic>,
}

/// Check handler `handler` of `component`, whose syntax is `syntax`.
pub fn check_handler(
    component: &ComponentSig,
    handler: &HandlerSig,
    syntax: ast::Handler<'_>,
    prelude: &Prelude,
) -> Checked {
    let mut cx = Cx {
        component,
        prelude,
        locals: Vec::new(),
        scopes: vec![Vec::new()],
        diags: Vec::new(),
    };
    let mut params = Vec::new();
    for p in &handler.params {
        let id = cx.declare(&p.name, p.ty, false, p.name_range);
        params.push(id);
    }
    let block = syntax.body();
    let stmts = block.map(|b| cx.block(b)).unwrap_or_default();
    let header_start = syntax
        .keyword()
        .map_or(syntax.range().start, |k| k.range.start);
    let header_end = block.map_or(syntax.range().end, |b| b.range().start);
    Checked {
        body: TypedBody {
            qualified: handler.qualified.clone(),
            component: component.name.clone(),
            event: handler.event.clone(),
            locals: cx.locals,
            params,
            stmts,
            range: block.map_or(syntax.range(), |b| b.range()),
            header: TextRange::new(header_start, header_end.max(header_start)),
        },
        diagnostics: cx.diags,
    }
}

struct Cx<'a> {
    component: &'a ComponentSig,
    prelude: &'a Prelude,
    locals: Vec<Local>,
    scopes: Vec<Vec<(String, LocalId)>>,
    diags: Vec<Diagnostic>,
}

impl Cx<'_> {
    fn declare(&mut self, name: &str, ty: Ty, mutable: bool, range: TextRange) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            mutable,
            range,
        });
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
                    None => Expr {
                        kind: ExprKind::Error,
                        ty: Ty::Error,
                        range: name.range,
                    },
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
                if let Some((_, v)) = self.component.var(&name.text) {
                    self.diags.push(
                        Diagnostic::error(
                            "P0202",
                            name.range,
                            format!("`{}` is already a member of `{}`", name.text, self.component.name),
                        )
                        .label(v.name_range, "the member")
                        .help("members are used by their bare name, so a local can't reuse one: rename the local"),
                    );
                }
                let local = self.declare(&name.text, ty, l.keyword() == "var", name.range);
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
                    Some(bop) => {
                        if !place_ty.is_error() && place_ty != Ty::Int {
                            self.diags.push(Diagnostic::error(
                                "P0305",
                                op_tok.range,
                                format!(
                                    "`{}` works on ints, but `{place_name}` is {}",
                                    op_tok.text,
                                    place_ty.a()
                                ),
                            ));
                        } else if !value.ty.fits(Ty::Int) {
                            self.diags.push(
                                Diagnostic::error(
                                    "P0306",
                                    value.range,
                                    format!(
                                        "`{place_name}` is an int, so `{}` needs an int, but this is {}",
                                        op_tok.text,
                                        value.ty.a()
                                    ),
                                )
                                .label(place_expr.range(), format!("`{place_name}` is an int")),
                            );
                        }
                        let _ = bop;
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
            AS::Return(r) => {
                if let Some(v) = r.value() {
                    let e = self.expr(v, None);
                    self.diags.push(
                        Diagnostic::error("P0307", e.range, "a handler gives nothing back")
                            .help("write `return` alone"),
                    );
                }
                Some(Stmt::Return { range })
            }
            AS::Expr(e) => {
                let e = self.expr(e.expr()?, None);
                if !matches!(e.kind, ExprKind::HostCall { .. } | ExprKind::Error) {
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
            None => Expr {
                kind: ExprKind::Error,
                ty: Ty::Error,
                range,
            },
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

    fn type_ref(&mut self, t: ast::TypeRef<'_>) -> Option<Ty> {
        let n = t.name()?;
        match Ty::from_name(&n.text) {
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

    fn unknown_name(&mut self, t: &patina_syntax::SyntaxToken) {
        let mut names: Vec<String> = self
            .scopes
            .iter()
            .flat_map(|s| s.iter().map(|(n, _)| n.clone()))
            .collect();
        names.extend(self.component.vars.iter().map(|v| v.name.clone()));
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

    /// Report when `e` doesn't fit `want`.
    fn expect(&mut self, e: &Expr, want: Ty, what: &str) {
        if !e.ty.fits(want) {
            self.diags.push(Diagnostic::error(
                "P0301",
                e.range,
                format!("{what} must be {}, but this is {}", want.a(), e.ty.a()),
            ));
        }
    }

    fn error_expr(range: TextRange) -> Expr {
        Expr {
            kind: ExprKind::Error,
            ty: Ty::Error,
            range,
        }
    }

    fn expr(&mut self, e: ast::Expr<'_>, expected: Option<Ty>) -> Expr {
        let range = e.range();
        match e.kind() {
            AK::Literal(t) => match literal(t, &mut self.diags) {
                Some((Const::Int(n), _)) => Expr {
                    kind: ExprKind::Int(n),
                    ty: Ty::Int,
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
                None => Self::error_expr(range),
            },
            AK::Name(t) => {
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
                if t.text == "self" {
                    self.diags.push(
                        Diagnostic::error("P0204", t.range, "members are used by their bare name")
                            .help("write `clicks`, not `self.clicks`: `self` only passes the whole component"),
                    );
                    return Self::error_expr(range);
                }
                self.unknown_name(t);
                Self::error_expr(range)
            }
            AK::Paren(inner) => match inner {
                Some(i) => self.expr(i, expected),
                None => Self::error_expr(range),
            },
            AK::Prefix { op, operand } => {
                let Some(operand) = operand else {
                    return Self::error_expr(range);
                };
                match op.text.as_str() {
                    "-" => {
                        let x = self.expr(operand, Some(Ty::Int));
                        self.expect(&x, Ty::Int, "`-`'s value");
                        Expr {
                            kind: ExprKind::Unary(UnOp::Neg, Box::new(x)),
                            ty: Ty::Int,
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
                    return Self::error_expr(range);
                };
                if op.text == "/" {
                    self.diags.push(
                        Diagnostic::error(
                            "P0304",
                            op.range,
                            "`/` divides exactly, which gives a float; floats aren't supported by this compiler yet",
                        )
                        .help("for whole-number division, use `div` (`7 div 2` is 3)")
                        .fix("use `div`", op.range, "div"),
                    );
                    return Self::error_expr(range);
                }
                let Some(bop) = BinOp::parse(&op.text) else {
                    return Self::error_expr(range);
                };
                self.binary(bop, lhs, rhs, op.range, range)
            }
            AK::Field { base, name } => {
                if let (Some(b), Some(n)) = (base, name) {
                    let receiver = self.expr(b, None);
                    if !receiver.ty.is_error() {
                        self.diags.push(Diagnostic::error(
                            "P0205",
                            n.range,
                            format!("{} has no field `{}`", receiver.ty.a(), n.text),
                        ));
                    }
                }
                Self::error_expr(range)
            }
            AK::Call { callee, args } => self.call(callee, &args, range),
            AK::Missing => Self::error_expr(range),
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
        let (operand, result) = match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                (Some(Ty::Int), Ty::Int)
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => (Some(Ty::Int), Ty::Bool),
            BinOp::And | BinOp::Or => (Some(Ty::Bool), Ty::Bool),
            BinOp::Eq | BinOp::Ne => (None, Ty::Bool),
        };
        let a = self.expr(lhs, operand);
        let b = self.expr(rhs, operand.or(Some(a.ty)));
        match operand {
            Some(want) => {
                for side in [&a, &b] {
                    if !side.ty.fits(want) {
                        self.diags.push(
                            Diagnostic::error(
                                "P0311",
                                side.range,
                                format!(
                                    "`{}` works on {}s, but this is {}",
                                    op.symbol(),
                                    want,
                                    side.ty.a()
                                ),
                            )
                            .label(op_range, "the operator"),
                        );
                    }
                }
            }
            None => {
                let ok = a.ty.fits(b.ty) || b.ty.fits(a.ty);
                let comparable = matches!(a.ty, Ty::Int | Ty::Bool | Ty::Str | Ty::Error);
                if !ok {
                    self.diags.push(
                        Diagnostic::error(
                            "P0312",
                            b.range,
                            format!("`{}` compares like with like, but this is {} and the other side is {}", op.symbol(), b.ty.a(), a.ty.a()),
                        )
                        .label(op_range, "the comparison"),
                    );
                } else if !comparable {
                    self.diags.push(Diagnostic::error(
                        "P0903",
                        op_range,
                        format!("comparing {}s isn't supported by this compiler yet", a.ty),
                    ));
                }
            }
        }
        Expr {
            kind: ExprKind::Binary(op, Box::new(a), Box::new(b)),
            ty: result,
            range,
        }
    }

    fn call(
        &mut self,
        callee: Option<ast::Expr<'_>>,
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Expr {
        let Some(callee) = callee else {
            return Self::error_expr(range);
        };
        let AK::Field {
            base: Some(base),
            name: Some(name),
        } = callee.kind()
        else {
            self.diags.push(Diagnostic::error(
                "P0904",
                callee.range(),
                "only functions on a value (`player.tell(…)`) are supported by this compiler yet",
            ));
            return Self::error_expr(range);
        };
        let receiver = self.expr(base, None);
        if receiver.ty.is_error() {
            for a in args {
                if let Some(v) = a.value() {
                    self.expr(v, None);
                }
            }
            return Self::error_expr(range);
        }
        let surface = receiver.ty.to_surface().unwrap_or(SurfaceTy::Unit);
        let method = self
            .prelude
            .method(surface, &name.text)
            .or_else(|| {
                // A player is also an entity: its body.
                (surface == SurfaceTy::Player)
                    .then(|| self.prelude.method(SurfaceTy::Entity, &name.text))
                    .flatten()
            })
            .cloned();
        let Some(method) = method else {
            let known: Vec<&str> = self
                .prelude
                .methods_of(surface)
                .map(|m| m.name.as_str())
                .collect();
            let mut d = Diagnostic::error(
                "P0206",
                name.range,
                format!("{} has no function `{}`", receiver.ty.a(), name.text),
            );
            if let Some(c) = closest(&name.text, known.iter().copied()) {
                d = d.help(format!("did you mean `{c}`?")).fix(
                    format!("change it to `{c}`"),
                    name.range,
                    c.to_string(),
                );
            }
            self.diags.push(d);
            return Self::error_expr(range);
        };
        let mut checked = Vec::new();
        for (i, p) in method.params.iter().enumerate() {
            let want = Ty::from_surface(p.ty);
            let Some(arg) = args.get(i) else {
                self.diags.push(Diagnostic::error(
                    "P0313",
                    TextRange::empty(range.end.saturating_sub(1)),
                    format!("`{}` needs its `{}`", method.name, p.name),
                ));
                checked.push(Self::error_expr(range));
                continue;
            };
            // The first argument is bare; the rest are labelled with their names [C12].
            match (i, arg.label()) {
                (0, Some(l)) => self.diags.push(
                    Diagnostic::error("P0314", l.range, "the first argument has no label")
                        .help("functions are named so their first argument is obvious"),
                ),
                (i, None) if i > 0 => self.diags.push(Diagnostic::error(
                    "P0315",
                    arg.range(),
                    format!("label this argument `{}:`", p.name),
                )),
                (_, Some(l)) if i > 0 && l.text != p.name => self.diags.push(Diagnostic::error(
                    "P0316",
                    l.range,
                    format!(
                        "`{}` has no `{}:`; this argument is `{}:`",
                        method.name, l.text, p.name
                    ),
                )),
                _ => {}
            }
            let Some(v) = arg.value() else {
                checked.push(Self::error_expr(arg.range()));
                continue;
            };
            let e = self.expr(v, Some(want));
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
                self.expect(&e, want, &format!("`{}`'s `{}`", method.name, p.name));
            }
            checked.push(e);
        }
        for extra in args.iter().skip(method.params.len()) {
            self.diags.push(Diagnostic::error(
                "P0318",
                extra.range(),
                format!(
                    "`{}` takes {} argument(s)",
                    method.name,
                    method.params.len()
                ),
            ));
        }
        Expr {
            kind: ExprKind::HostCall {
                binding: method.id,
                receiver: Box::new(receiver),
                args: checked,
            },
            ty: Ty::from_surface(method.result),
            range,
        }
    }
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
