//! Values from a player's screen [A7]: a value a request carries was chosen on the
//! player's machine, which a tampered client controls, so it carries a "from a
//! player's screen" mark until it has been compared with something, and keeping it
//! unchecked is a warning, P0519. A flow pass over the mod's checked bodies, in the
//! checker alone: nothing is emitted for it.
//!
//! - **What is marked:** each value an `on request` handler is given after its sender
//!   (whom the engine fills in) that has a size a client could push past what the
//!   screen offers: an `int`, a `float`, a place (`Vec3`, `BlockPos`), or one of those
//!   that may be missing. A `bool`, an enum's case, a `string` (at most 256 bytes, the
//!   engine's), an `Entity` (found again in the sender's view) and a record of a kind
//!   of data (sent by its id) are any of their values alike, and carry no mark.
//! - **What it marks:** a local worked out of a marked value (`let total = price * 2`,
//!   a struct or a list written out with it, a field of it), as it was made. What a
//!   call, a lookup or a host read gives is the game's own (`inventory.take(slot)`
//!   gives an item that was there), and carries no mark; nor does a local given an
//!   unmarked value.
//! - **What checks it:** comparing it with something, anywhere in the handler before it
//!   is kept: in a comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`), `min`/`max`, `in
//!   a..b`, an `if`'s or a `while`'s condition, a `match`'s value or a `where` guard.
//!   Every marked local the comparison mentions is checked from there on, so `if price
//!   < 1 { return }` checks `price`, and `if at.y > 200 { return }` checks `at`. Order
//!   is the code's order; which way a branch went isn't followed.
//! - **Where it matters:** kept. A `var` set from it (`price = p`, `total += p`), a map
//!   `var`'s entry set (`listings[id] = …`, its key or its value), a `var` list changed
//!   with it, a block's property, an amount minted from it (`Coins.mint(n)`), or the
//!   mod's own function it is handed to that keeps the parameter it takes it as, in any
//!   of these ways (`player.CoinPurse.earn(count)`, whose body mints `amount`), worked
//!   out through the functions that function calls. Reading it, a message, a lookup
//!   (`listings[id]`, `inventory.take(slot)`: a bad one finds nothing), and another
//!   mod's function, whose body this build doesn't have, don't keep it.

use std::collections::BTreeMap;

use patina_syntax::TextRange;

use crate::diag::Diagnostic;
use crate::items::ComponentSig;
use crate::prelude::HostPrelude;
use crate::thir::{
    BinOp, Expr, ExprKind, LocalId, Node, Place, Stmt, TypedBody, children, stmt_children, walk,
};
use crate::ty::Ty;

/// Which body of its component a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Handler(usize),
    Fn(usize),
    Other,
}

/// A checked body of the mod.
pub struct BodyIn<'a> {
    pub component: usize,
    pub which: Which,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// Whether a request's value (or a function's parameter) of type `ty` carries the mark.
pub fn marked(ty: Ty, prelude: &HostPrelude) -> bool {
    match ty {
        Ty::Opt(t) => marked(*t, prelude),
        Ty::Int | Ty::Float => true,
        t => ["Vec3", "BlockPos"]
            .iter()
            .any(|name| prelude.host_ty(name) == Some(t)),
    }
}

/// How a value is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kept {
    State,
    Block,
    Mint,
    /// Handed to the mod's function `.0`, which keeps it as `.1` says.
    Call(String, Box<Kept>),
}

impl Kept {
    /// As a clause after "is": "kept in the component's state", "handed to
    /// `CoinPurse.earn`, which mints an amount of it,".
    fn said(&self) -> String {
        match self {
            Kept::State => "kept in the component's state".into(),
            Kept::Block => "kept in a block's property".into(),
            Kept::Mint => "minted into an amount".into(),
            Kept::Call(f, how) => format!("handed to `{f}`, which {},", how.does()),
        }
    }

    /// What a function does with the value: "keeps it in its component's state".
    fn does(&self) -> String {
        match self {
            Kept::State => "keeps it in its component's state".into(),
            Kept::Block => "keeps it in a block's property".into(),
            Kept::Mint => "mints an amount of it".into(),
            Kept::Call(f, _) => format!("hands it to `{f}`, which keeps it"),
        }
    }
}

/// The mod's functions, by component and index: each parameter (by its place) a
/// marked value handed to it is kept through, and how.
type Keeps = BTreeMap<(usize, usize), BTreeMap<usize, Kept>>;

/// The marked parameters of `body`, from the `skip`th on, each with its place.
fn marked_params(
    body: &TypedBody,
    prelude: &HostPrelude,
    skip: usize,
) -> BTreeMap<LocalId, (LocalId, usize)> {
    body.params
        .iter()
        .enumerate()
        .skip(skip)
        .filter(|(_, p)| {
            body.locals
                .get(p.0 as usize)
                .is_some_and(|l| marked(l.ty, prelude))
        })
        .map(|(i, &p)| (p, (p, i)))
        .collect()
}

/// P0519 for each place a request's unchecked value is kept.
pub fn check(
    components: &[ComponentSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
) -> Vec<Diagnostic> {
    let requests: Vec<&BodyIn<'_>> = bodies
        .iter()
        .filter(|b| match b.which {
            Which::Handler(h) => components
                .get(b.component)
                .and_then(|c| c.handlers.get(h))
                .is_some_and(|h| h.request.is_some()),
            _ => false,
        })
        .collect();
    if requests.is_empty() {
        return Vec::new();
    }
    // Each function's parameters it keeps, worked out until nothing changes: a
    // function keeps what the functions it hands it to keep.
    let fns: Vec<(usize, usize, &TypedBody)> = bodies
        .iter()
        .filter_map(|b| match b.which {
            Which::Fn(f) => Some((b.component, f, b.body)),
            _ => None,
        })
        .collect();
    let mut keeps = Keeps::new();
    loop {
        let mut changed = Vec::new();
        for &(c, f, body) in &fns {
            let mut pass = Pass::new(&keeps, components);
            pass.noted = marked_params(body, prelude, 0);
            if pass.noted.is_empty() {
                continue;
            }
            pass.stmts(&body.stmts);
            let mine = keeps.get(&(c, f));
            for (_, _, (_, i), how) in pass.found {
                if mine.is_none_or(|m| !m.contains_key(&i)) {
                    changed.push(((c, f), i, how));
                }
            }
        }
        if changed.is_empty() {
            break;
        }
        for (at, i, how) in changed {
            keeps.entry(at).or_default().entry(i).or_insert(how);
        }
    }
    let mut out = Vec::new();
    for b in requests {
        let body = b.body;
        let mut pass = Pass::new(&keeps, components);
        pass.noted = marked_params(body, prelude, 1);
        if pass.noted.is_empty() {
            continue;
        }
        pass.stmts(&body.stmts);
        let name = |l: LocalId| {
            body.locals
                .get(l.0 as usize)
                .map_or_else(|| "?".to_string(), |l| l.name.clone())
        };
        for (local, at, (origin, _), how) in pass.found {
            let (shown, from) = (name(local), name(origin));
            let came = if shown == from {
                format!("`{shown}` came from the player's screen")
            } else {
                format!("`{shown}` is made from `{from}`, which came from the player's screen")
            };
            let mut d = Diagnostic::warning(
                "P0519",
                at,
                format!("{came} and is {} without being checked", how.said()),
            )
            .help(format!(
                "a tampered client can send any value: compare `{from}` with what the screen offers before keeping it (`if {from} < 1 {{ return }}`)"
            ));
            d.file = b.file.to_string();
            out.push(d);
        }
    }
    out
}

struct Pass<'a> {
    keeps: &'a Keeps,
    components: &'a [ComponentSig],
    /// Each local holding a marked value not yet compared, with the parameter it came
    /// from and that parameter's place.
    noted: BTreeMap<LocalId, (LocalId, usize)>,
    /// Each place a marked value is kept: the local read, where, its parameter, how.
    found: Vec<(LocalId, TextRange, (LocalId, usize), Kept)>,
}

impl<'a> Pass<'a> {
    fn new(keeps: &'a Keeps, components: &'a [ComponentSig]) -> Self {
        Pass {
            keeps,
            components,
            noted: BTreeMap::new(),
            found: Vec::new(),
        }
    }

    /// The marked locals `e` is worked out of, each with where it is read, in the
    /// code's order: through sums, conversions, a struct, a list, a map or a case's
    /// values written out, a field, an optional's value or default, an `if`'s values.
    /// A call, a lookup or a host read gives the game's own value, and isn't looked
    /// into.
    fn made_of(&self, e: &Expr, out: &mut Vec<(LocalId, TextRange)>) {
        let mut each = |x: &Expr| self.made_of(x, out);
        match &e.kind {
            ExprKind::Local(id) => {
                if self.noted.contains_key(id) {
                    out.push((*id, e.range));
                }
            }
            ExprKind::Binary(_, a, b) | ExprKind::VecWith(_, a, b) => {
                each(a);
                each(b);
            }
            ExprKind::Unary(_, a)
            | ExprKind::ToInt(_, a)
            | ExprKind::ToFloat(a)
            | ExprKind::Some(a)
            | ExprKind::VecOp(_, a)
            | ExprKind::Field { base: a, .. } => each(a),
            // A host value's own part read without arguments (`at.z` on a block
            // place): made of the value it is read from.
            ExprKind::HostCall { receiver, args, .. } if args.is_empty() => each(receiver),
            ExprKind::OptOr { value, default } => {
                each(value);
                each(default);
            }
            ExprKind::StructLit { fields: xs, .. }
            | ExprKind::CaseValue { args: xs, .. }
            | ExprKind::ListOf(xs)
            | ExprKind::Maths(_, xs) => xs.iter().for_each(each),
            ExprKind::MapOf(pairs) => {
                for (k, v) in pairs {
                    each(k);
                    each(v);
                }
            }
            ExprKind::If {
                then_value,
                else_value,
                ..
            } => {
                each(then_value);
                each(else_value);
            }
            _ => {}
        }
    }

    fn reads(&self, e: &Expr) -> Vec<(LocalId, TextRange)> {
        let mut out = Vec::new();
        self.made_of(e, &mut out);
        out
    }

    /// `e` is compared with something: every marked local it mentions, anywhere in it,
    /// is checked from here on.
    fn compared(&mut self, e: &Expr) {
        let mut seen = Vec::new();
        mentions(e, &mut seen);
        for id in seen {
            self.noted.remove(&id);
        }
    }

    /// Each marked value `e` is worked out of is kept, as `how` says.
    fn kept(&mut self, e: &Expr, how: Kept) {
        for (id, at) in self.reads(e) {
            let origin = self.noted[&id];
            self.found.push((id, at, origin, how.clone()));
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { local, init, .. } => {
                self.expr(init);
                self.made(*local, init, true);
            }
            Stmt::Assign {
                place, op, value, ..
            } => {
                self.expr(value);
                match place {
                    Place::Local(l) => self.made(*l, value, op.is_none()),
                    Place::Var(_) => self.kept(value, Kept::State),
                    Place::BlockProp(_) => self.kept(value, Kept::Block),
                }
            }
            Stmt::MapSet { key, value, .. } => {
                self.expr(key);
                self.expr(value);
                self.kept(key, Kept::State);
                self.kept(value, Kept::State);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                self.expr(cond);
                self.compared(cond);
                self.stmts(then);
                self.stmts(otherwise);
            }
            Stmt::While {
                cond, body, step, ..
            } => {
                self.expr(cond);
                self.compared(cond);
                self.stmts(body);
                self.stmts(step);
            }
            Stmt::IfLet {
                local,
                value,
                then,
                otherwise,
                ..
            } => {
                self.expr(value);
                self.made(*local, value, true);
                self.stmts(then);
                self.stmts(otherwise);
            }
            _ => {
                let (mut exprs, mut lists): (Vec<&Expr>, Vec<&[Stmt]>) = (Vec::new(), Vec::new());
                stmt_children(s, &mut |e| exprs.push(e), &mut |l| lists.push(l));
                for e in exprs {
                    self.expr(e);
                }
                for l in lists {
                    self.stmts(l);
                }
            }
        }
    }

    /// Local `l` set from `value`: it carries the mark of the first marked value it is
    /// worked out of; set (not added to) from none, it carries none.
    fn made(&mut self, l: LocalId, value: &Expr, replaces: bool) {
        match self.reads(value).first() {
            Some((id, _)) => {
                let origin = self.noted[id];
                self.noted.insert(l, origin);
            }
            None if replaces => {
                self.noted.remove(&l);
            }
            None => {}
        }
    }

    /// A call of the mod's function `(component, func)` with `args`: each argument a
    /// parameter it keeps is given is kept.
    fn call(&mut self, component: u16, func: usize, qualified: &str, args: &[Expr]) {
        let c = usize::from(component);
        if self.components.get(c).is_none_or(|c| c.foreign.is_some()) {
            return;
        }
        let Some(kept) = self.keeps.get(&(c, func)) else {
            return;
        };
        let name = qualified
            .rsplit("::")
            .next()
            .unwrap_or(qualified)
            .to_string();
        for (i, how) in kept {
            if let Some(arg) = args.get(*i) {
                self.kept(arg, Kept::Call(name.clone(), Box::new(how.clone())));
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Binary(op, a, b)
                if matches!(
                    op,
                    BinOp::Eq
                        | BinOp::Ne
                        | BinOp::Lt
                        | BinOp::Le
                        | BinOp::Gt
                        | BinOp::Ge
                        | BinOp::Min
                        | BinOp::Max
                ) =>
            {
                self.expr(a);
                self.expr(b);
                self.compared(e);
            }
            ExprKind::InRange { value, range } => {
                self.expr(value);
                self.expr(range);
                self.compared(value);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                self.compared(scrutinee);
                for a in arms {
                    self.stmts(&a.binds);
                    if let Some(g) = &a.guard {
                        self.expr(g);
                        self.compared(g);
                    }
                    self.stmts(&a.stmts);
                    if let Some(v) = &a.value {
                        self.expr(v);
                    }
                }
            }
            ExprKind::If {
                cond,
                then,
                then_value,
                otherwise,
                else_value,
            } => {
                self.expr(cond);
                self.compared(cond);
                self.stmts(then);
                self.expr(then_value);
                self.stmts(otherwise);
                self.expr(else_value);
            }
            ExprKind::ListEdit {
                place: Place::Var(_),
                index,
                value,
                ..
            } => {
                self.inside(e);
                if let Some(v) = value {
                    self.kept(v, Kept::State);
                }
                if let Some(i) = index {
                    self.kept(i, Kept::State);
                }
            }
            ExprKind::ListSet { list, value, .. } if matches!(list.kind, ExprKind::Var(_)) => {
                self.inside(e);
                self.kept(value, Kept::State);
            }
            ExprKind::Mint { count, .. } => {
                self.inside(e);
                self.kept(count, Kept::Mint);
            }
            ExprKind::Call {
                component,
                func,
                qualified,
                args,
                ..
            }
            | ExprKind::Start {
                component,
                func,
                qualified,
                args,
                ..
            }
            | ExprKind::RemoteCall {
                component,
                func,
                qualified,
                args,
                ..
            } => {
                self.inside(e);
                self.call(*component, *func, qualified, args);
            }
            _ => self.inside(e),
        }
    }

    /// What is inside `e`, in order.
    fn inside(&mut self, e: &Expr) {
        let (mut exprs, mut lists): (Vec<&Expr>, Vec<&[Stmt]>) = (Vec::new(), Vec::new());
        children(e, &mut |x| exprs.push(x), &mut |l| lists.push(l));
        for x in exprs {
            self.expr(x);
        }
        for l in lists {
            self.stmts(l);
        }
    }
}

/// Every local `e` mentions, anywhere in it.
fn mentions(e: &Expr, out: &mut Vec<LocalId>) {
    if let ExprKind::Local(id) = e.kind {
        out.push(id);
    }
    let mut lists: Vec<&[Stmt]> = Vec::new();
    children(e, &mut |x| mentions(x, out), &mut |l| lists.push(l));
    for l in lists {
        walk(l, &mut |n| {
            if let Node::Expr(x) = n
                && let ExprKind::Local(id) = x.kind
            {
                out.push(id);
            }
            true
        });
    }
}
