//! Unique values [A6]: an item stack, an amount (`Coins`), a struct that holds one,
//! and a `T?` of one. Each is in one place at a time: what a body holds is handed
//! on (to a call that takes it, into a map, merged, burned, returned) on every
//! path, never copied, never left to vanish. A flow pass over a checked body, in
//! the checker alone: nothing is emitted for it. The engine's backstop stays (a run
//! that ends holding a value fails `unbalanced`); this pass is meant to make it
//! unreachable.
//!
//! A *place* is a local and a field path in it (`sold.item`). Each unique part of a
//! place is held, given, given on some paths only, a look, or empty (a `T?` known
//! to be none). A struct is given by its parts: after `sold.item` is given,
//! `sold.price` is still there.
//!
//! - **Held** comes from a call that gives a unique value (`take`, `withdraw`, a
//!   mod's own function), `m.remove(k)`, `split`, `mint`, a struct built of held
//!   values, and a parameter of a mod's function: it takes what it is given, and
//!   the body must hand it on (Q7).
//! - **A look** comes from `m[k]`, a loop's value over a map and a map's `values`,
//!   and from an item of a list of unique values (`drops[0]`, `drops.first`): its
//!   parts can be read, never handed over.
//! - **A list of unique values** (`let drops = Loot.roll(…)`) is unique as a whole:
//!   `remove(at:)` takes an item out, held; a `for` over it takes the list, and each
//!   turn holds its item, to hand on before the turn ends, with no way out of the
//!   loop while items are still to come (P0726) [B7].
//! - **`fail` is a way out that holds nothing**: a failed call is undone [A2], so
//!   what it held goes back. A failure that is handled (`??`, `match`) undoes the
//!   call together with what its arguments did, one nested run (A2 as amended by
//!   rung 12's open question 2): what they took goes back where it came from, and a
//!   value they made is gone. So `nest.put(beak.take()) ?? return` holds nothing on
//!   the way out, and `nest.put(stack) ?? return` still holds `stack`.
//! - **A wait ends the run**, and what a run holds must be handed on before it
//!   ends: nothing is held across a wait.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use patina_syntax::TextRange;

use crate::check::CheckCx;
use crate::diag::Diagnostic;
use crate::items::UnitSig;
use crate::thir::{
    BinOp, BodyKind, ConservedUse, Expr, ExprKind, InterpPart, ListEdit, ListFn, Local, LocalId,
    MapAll, MapOp, Node, Pat, Place, Stmt, Trigger, WaitKind, walk,
};
use crate::ty::Ty;

/// A body to check.
pub struct BodyIn<'a> {
    pub unit: &'a UnitSig,
    pub kind: BodyKind,
    /// `AuctionHouse.purchase`.
    pub qualified: &'a str,
    pub locals: &'a [Local],
    pub params: &'a [LocalId],
    pub stmts: &'a [Stmt],
    /// The body's code.
    pub range: TextRange,
    /// Its syntax, for where in a line a mistake is said and what a fix writes.
    pub code: Option<&'a patina_syntax::SyntaxNode>,
}

/// What the body does with its unique values that it may not, in source order.
pub fn check(cx: CheckCx<'_>, b: &BodyIn<'_>) -> Vec<Diagnostic> {
    walked(cx, b).map_or_else(Vec::new, |mut p| {
        p.diags.sort_by_key(|d| d.range.start);
        p.diags
    })
}

/// Where the body's unique values are spent, in source order: each place written
/// where its value is handed over (`stack` in `nest.put(stack)`, `let a = b`'s
/// `b`), and each place written after that (P0721, P0722). An editor greys them
/// out (the language server's `spent` modifier), so what is no longer there reads
/// as gone.
pub fn spent(cx: CheckCx<'_>, b: &BodyIn<'_>) -> Vec<TextRange> {
    let mut out = walked(cx, b).map_or_else(Vec::new, |p| p.spent);
    out.sort_by_key(|r| (r.start, r.end));
    out.dedup();
    out
}

/// The pass, walked over the body; `None` for a body that holds nothing unique.
fn walked<'a>(cx: CheckCx<'a>, b: &'a BodyIn<'a>) -> Option<Pass<'a>> {
    if b.kind == BodyKind::Upgrade || !holds_any(b) {
        return None;
    }
    let mut p = Pass {
        cx,
        b,
        flow: Some(Flow::new()),
        scopes: vec![Scope::default()],
        loops: Vec::new(),
        quiet: 0,
        told: BTreeSet::new(),
        diags: Vec::new(),
        reads: Vec::new(),
        took: Vec::new(),
        returning: false,
        closure: 0,
        guard: false,
        closure_took: Vec::new(),
        rolls: Vec::new(),
        spent: Vec::new(),
    };
    // A parameter of a unique type takes what it is given (Q7). A struct's own
    // function reads its parameters, `self` among them: it changes nothing, so it
    // hands nothing on (dec:621-627) [unique into generics].
    let own = matches!(
        b.unit.holder,
        crate::items::Holder::Struct(_) | crate::items::Holder::Free
    ) && b.kind == BodyKind::Fn;
    for id in b.params {
        let v = if own {
            Val::Look(Rc::new(Source {
                map: String::new(),
                key: String::new(),
                value: String::new(),
                name: None,
                index: None,
                of_fn: Some(reader(b)),
                list: None,
            }))
        } else {
            Val::Fresh
        };
        p.bind(*id, v, b.range);
    }
    for s in b.stmts {
        p.stmt(s);
    }
    let end = b.stmts.last().map_or(b.range, Stmt::range);
    p.close_scope_in(b.stmts, end);
    Some(p)
}

/// Whether anything in the body is unique: a body with nothing unique has nothing
/// to follow, and is not walked again (code nests as deep as its source, call K).
fn holds_any(b: &BodyIn<'_>) -> bool {
    if b.locals.iter().any(|l| l.ty.is_unique()) {
        return true;
    }
    let mut found = false;
    walk(b.stmts, &mut |n| {
        if let Node::Expr(e) = n
            && e.ty.is_unique()
        {
            found = true;
        }
        !found
    });
    found
}

/// The unique parts of a value of type `ty`, as field paths: `[]` for a value that
/// is unique as a whole, and each field holding one for a struct.
fn parts(ty: Ty) -> Vec<Vec<usize>> {
    match ty {
        // A `unique struct` of plain values is one part, the whole of it: what it
        // holds is spent with it [A6; lang-core-4]. One that holds an item stack or
        // coins is followed by those, as any struct holding one is.
        Ty::Struct(s) if s.unique && !s.fields.iter().any(|(_, t)| t.is_unique()) => {
            vec![Vec::new()]
        }
        Ty::Struct(s) if ty.is_unique() => {
            let mut out = Vec::new();
            for (i, (_, t)) in s.fields.iter().enumerate() {
                for mut p in parts(*t) {
                    p.insert(0, i);
                    out.push(p);
                }
            }
            out
        }
        t if t.is_unique() => vec![Vec::new()],
        _ => Vec::new(),
    }
}

/// Whether case `case` of enum type `ty` holds a unique value.
fn holds_part(ty: Ty, case: u16) -> bool {
    matches!(ty, Ty::Payload(p) if p.cases.get(usize::from(case))
        .is_some_and(|(_, fields)| fields.iter().any(|(_, t)| t.is_unique())))
}

/// A function that only reads what it is given, as an error names it: a struct's, or one
/// at the top of a file, by its own name.
fn reader(b: &BodyIn<'_>) -> String {
    match b.unit.holder {
        crate::items::Holder::Free => {
            let name = b.qualified.rsplit('.').next().unwrap_or(b.qualified);
            format!("`{name}` is a function at the top of a file")
        }
        _ => format!("`{}` is a struct's function", b.qualified),
    }
}

/// Where a look comes from: `listings[id]`, a loop over `listings`.
#[derive(Debug, PartialEq)]
struct Source {
    /// The map var's name.
    map: String,
    /// The key as written (`id`), or `…`.
    key: String,
    /// The map's value in words (`listing`).
    value: String,
    /// The map's name where it is read, when there is one to point at.
    name: Option<TextRange>,
    /// `listings[id]`, which the fix replaces.
    index: Option<TextRange>,
    /// A parameter of a struct's own function (its qualified name), which reads what
    /// it is given and hands nothing on: struct functions change nothing (dec:621-627).
    of_fn: Option<String>,
    /// An item of a list of unique values, and how it was read (`drops[0]`,
    /// `drops.first`): `map` is then the list as written and `key` the place to
    /// take it out at [B7].
    list: Option<String>,
}

/// A hand-over: where, and to whom when it can be said ("the buyer").
#[derive(Clone, Debug, PartialEq)]
struct Gift {
    at: TextRange,
    to: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Held,
    Given(Gift),
    /// Given on some paths, held on others.
    Maybe(Gift),
    Look(Rc<Source>),
    /// A `T?` known to be none: nothing to hand on.
    Empty,
}

/// Each unique part of each local in scope, by the local and the part's path.
type Flow = BTreeMap<(LocalId, Vec<usize>), State>;

/// What an expression gives, as far as unique values go.
#[derive(Clone, Debug)]
enum Val {
    /// Nothing unique, or nothing the pass follows.
    Plain,
    /// A new value no place holds yet: it must be handed on or bound.
    Fresh,
    /// A new unique value made by the expression at this range, which `value` gives
    /// for what would be `Fresh`: handed on or bound it is `Fresh`, and read alone
    /// (`Loot.roll(@t).count`) it vanishes there, said where it is made.
    Made(TextRange),
    /// `none`.
    Empty,
    /// A place, read or handed over by what takes it: its local, its field path, and
    /// the expression as written.
    Place(LocalId, Vec<usize>, TextRange),
    /// A look, and where it comes from.
    Look(Rc<Source>),
}

/// A block's scope.
#[derive(Default)]
struct Scope {
    /// Its locals that have unique parts.
    locals: Vec<LocalId>,
    /// The `defer`s reached in it so far, each as written: they run at each way out.
    defers: Vec<(Rc<[Stmt]>, TextRange)>,
}

struct Loop {
    range: TextRange,
    /// How many scopes were open outside it.
    depth: usize,
    breaks: Vec<Option<Flow>>,
    conts: Vec<Option<Flow>>,
}

struct Pass<'a> {
    cx: CheckCx<'a>,
    b: &'a BodyIn<'a>,
    /// What is held where, here; `None` where no code runs (after a way out).
    flow: Option<Flow>,
    /// The open scopes, outermost first.
    scopes: Vec<Scope>,
    loops: Vec<Loop>,
    /// Above 0 while a loop's state is being found: nothing is said.
    quiet: u32,
    /// What was said, so each place and each look is said once.
    told: BTreeSet<(u8, TextRange)>,
    diags: Vec<Diagnostic>,
    /// `let kind = sold.item.kind`: each read bound to a local (its name, the read
    /// as written, where the `let` is).
    reads: Vec<(String, String, u32)>,
    /// What calls took, and how each part was before: given back where a call
    /// fails.
    took: Vec<((LocalId, Vec<usize>), State)>,
    /// Inside a `return`'s value.
    returning: bool,
    /// Inside a closure, or an arm's `where`, which computes only.
    closure: u32,
    /// The innermost of those is an arm's `where`.
    guard: bool,
    /// What a closure handed over (P0725), and where: counted as handed over once
    /// the closure is read, so its mistake is the one said, not that the value is
    /// lost after it.
    closure_took: Vec<(LocalId, Vec<usize>, TextRange)>,
    /// The loops over a roll's stacks (`for stack in Loot.roll(…)`), or over a list
    /// of unique values a local keeps, open here, by their place among
    /// [`Self::loops`], and what still has stacks to hand on (`the roll`,
    /// `` `drops` ``): each stack is handed on in its turn, so none may stop early
    /// or wait [B7; blocks-1b].
    rolls: Vec<(usize, String)>,
    /// Each place written where its value is handed over, or after ([`spent`]).
    spent: Vec<TextRange>,
}

fn merge(a: Option<Flow>, b: Option<Flow>) -> Option<Flow> {
    let (a, b) = match (a, b) {
        (None, x) | (x, None) => return x,
        (Some(a), Some(b)) => (a, b),
    };
    let mut out = a;
    for (k, y) in b {
        let s = match out.remove(&k) {
            Some(x) => meet(x, y),
            None => y,
        };
        out.insert(k, s);
    }
    Some(out)
}

fn meet(x: State, y: State) -> State {
    use State::*;
    if x == y {
        return x;
    }
    match (x, y) {
        (Maybe(g), _) | (_, Maybe(g)) => Maybe(g),
        (Given(g), Held) | (Held, Given(g)) => Maybe(g),
        (Given(g), _) | (_, Given(g)) => Given(g),
        (Look(s), _) | (_, Look(s)) => Look(s),
        // There on one path, none on the other: it must be handed on there.
        _ => Held,
    }
}

/// A name as said in a sentence: `the buyer`.
fn the(name: &str) -> String {
    format!("the {}", name.replace('_', " "))
}

/// A type's name in words: `ItemStack` is "item stack".
fn words(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// `sold.item`'s token in a use: the field's name, or the local's.
fn last_name(range: TextRange, name: &str) -> TextRange {
    let len = name.len() as u32;
    if range.len() > len {
        TextRange::new(range.end - len, range.end)
    } else {
        range
    }
}

impl Pass<'_> {
    /// `r` is written where its value is spent, or after ([`spent`]): kept on the
    /// walk that is said, not on a loop's turns that only find its state.
    fn spend(&mut self, r: TextRange) {
        if self.quiet == 0 {
            self.spent.push(r);
        }
    }

    fn say(&mut self, kind: u8, key: TextRange, d: Diagnostic) {
        if self.quiet > 0 || !self.told.insert((kind, key)) {
            return;
        }
        self.diags.push(d);
    }

    fn get(&self, key: &(LocalId, Vec<usize>)) -> Option<State> {
        self.flow.as_ref()?.get(key).cloned()
    }

    fn set(&mut self, key: (LocalId, Vec<usize>), st: State) {
        if let Some(f) = &mut self.flow {
            f.insert(key, st);
        }
    }

    fn local(&self, id: LocalId) -> &Local {
        &self.b.locals[id.0 as usize]
    }

    /// The parts of `id` under `path` (or the part `path` is in).
    fn under(&self, id: LocalId, path: &[usize]) -> Vec<(LocalId, Vec<usize>)> {
        let Some(f) = &self.flow else {
            return Vec::new();
        };
        f.keys()
            .filter(|(l, p)| *l == id && (p.starts_with(path) || path.starts_with(p)))
            .cloned()
            .collect()
    }

    /// A place as written: `sold.item`.
    fn place_text(&self, id: LocalId, path: &[usize]) -> String {
        let mut out = self.local(id).name.clone();
        let mut ty = self.local(id).ty;
        for i in path {
            match ty {
                Ty::Struct(s) => {
                    out.push('.');
                    out.push_str(&s.fields[*i].0);
                    ty = s.fields[*i].1;
                }
                _ => break,
            }
        }
        out
    }

    /// The last name of a place: `item` of `sold.item`.
    fn place_last(&self, id: LocalId, path: &[usize]) -> String {
        let text = self.place_text(id, path);
        text.rsplit('.').next().unwrap_or(&text).to_string()
    }

    /// An expression as written, where it is a simple read: `sold.item.kind`.
    fn render(&self, e: &Expr) -> String {
        match &e.kind {
            ExprKind::Local(id) => self.local(*id).name.clone(),
            ExprKind::Field { base, index } => {
                let name = match base.ty {
                    Ty::Struct(s) => s.fields.get(*index).map(|f| f.0.clone()),
                    _ => ["x", "y", "z"].get(*index).map(|s| s.to_string()),
                };
                format!(
                    "{}.{}",
                    self.render(base),
                    name.unwrap_or_else(|| "…".into())
                )
            }
            ExprKind::HostCall {
                binding,
                receiver,
                args,
                ..
            } if args.is_empty() => {
                let name = self
                    .cx
                    .prelude
                    .binding(*binding)
                    .map_or("…".to_string(), |m| m.name.clone());
                format!("{}.{name}", self.render(receiver))
            }
            ExprKind::MapKey { op, var, key } => {
                let (m, k) = (&self.b.unit.vars[*var].name, self.render(key));
                match op {
                    MapOp::Get => format!("{m}[{k}]"),
                    MapOp::Remove => format!("{m}.remove({k})"),
                    MapOp::Contains => format!("{m}.contains({k})"),
                }
            }
            ExprKind::MapAll { op, var } => {
                let m = &self.b.unit.vars[*var].name;
                match op {
                    MapAll::Count => format!("{m}.count"),
                    MapAll::Keys => format!("{m}.keys"),
                    MapAll::Values => format!("{m}.values"),
                }
            }
            ExprKind::Int(n) => n.to_string(),
            ExprKind::Var(i) => self.b.unit.vars[*i].name.clone(),
            ExprKind::Setting(i) => self.b.unit.settings[*i].name.clone(),
            ExprKind::SelfEntity => "entity".into(),
            ExprKind::Host(h) => h.node.shown.unwrap_or("…").into(),
            _ => "…".into(),
        }
    }

    /// Who a call's receiver is, when it is a local: "the buyer" of
    /// `buyer.inventory.give(…)`.
    fn whom(&self, receiver: &Expr) -> Option<String> {
        match &receiver.kind {
            ExprKind::Local(id) => Some(the(&self.local(*id).name)),
            ExprKind::HostCall { receiver, .. } => self.whom(receiver),
            ExprKind::Field { base, .. }
            | ExprKind::BodyOf(base)
            | ExprKind::PlacedEntity(base) => self.whom(base),
            _ => None,
        }
    }

    /// The body's function in a sentence, or the run for a handler, which can't fail.
    fn what_fails(&self) -> String {
        let name = self
            .b
            .qualified
            .rsplit('.')
            .next()
            .unwrap_or(self.b.qualified);
        if self.b.kind == BodyKind::Fn && !name.contains('#') {
            the(name)
        } else {
            "the run".into()
        }
    }

    /// A local takes what `v` is: a place's parts move into it, a new value is held.
    fn bind(&mut self, id: LocalId, v: Val, at: TextRange) {
        let ps = parts(self.local(id).ty);
        if ps.is_empty() {
            return;
        }
        // A `var` given a new value stays in the scope it was declared in.
        if !self.scopes.iter().any(|s| s.locals.contains(&id))
            && let Some(s) = self.scopes.last_mut()
        {
            s.locals.push(id);
        }
        let st = match v {
            Val::Place(src, path, range) => self.moved(src, &path, range, id, at),
            Val::Look(s) => State::Look(s),
            Val::Empty => State::Empty,
            Val::Fresh | Val::Made(_) | Val::Plain => State::Held,
        };
        for p in ps {
            self.set((id, p), st.clone());
        }
    }

    /// `let a = b`: `b`'s parts are `a`'s now, and `b` is given. A look stays a look.
    fn moved(
        &mut self,
        src: LocalId,
        path: &[usize],
        range: TextRange,
        to: LocalId,
        at: TextRange,
    ) -> State {
        let leaves = self.under(src, path);
        let states: Vec<State> = leaves.iter().filter_map(|k| self.get(k)).collect();
        if let Some(State::Look(s)) = states.first() {
            return State::Look(s.clone());
        }
        if states.iter().all(|s| *s == State::Empty) && !states.is_empty() {
            return State::Empty;
        }
        for (k, st) in leaves.iter().zip(&states) {
            match st {
                State::Given(g) => self.gone(src, path, range, g, None),
                State::Maybe(g) => self.maybe(src, path, range, g),
                _ => {}
            }
            let gift = Gift {
                at,
                to: Some(format!("`{}`", self.local(to).name)),
            };
            self.set(k.clone(), State::Given(gift));
        }
        self.spend(range);
        State::Held
    }

    /// `v` is read: a part of it that is given is said, and a unique value made
    /// here and only read vanishes.
    fn read(&mut self, v: &Val, outer: Option<&Expr>) {
        if let Val::Made(at) = v {
            return self.only_read(*at, outer);
        }
        let Val::Place(id, path, range) = v else {
            return;
        };
        for k in self.under(*id, path) {
            match self.get(&k) {
                Some(State::Given(g)) => self.gone(*id, path, *range, &g, outer),
                Some(State::Maybe(g)) => self.maybe(*id, path, *range, &g),
                _ => {}
            }
        }
    }

    /// P0706 where a unique value is made and only read: `Loot.roll(@t).count`
    /// reads the roll's count, and the stacks are never given to anyone. What reads
    /// it is named when it is a property (`outer`).
    fn only_read(&mut self, at: TextRange, outer: Option<&Expr>) {
        if self.closure > 0 && !self.guard {
            return;
        }
        let what = match self.written(at) {
            Some(text) => format!("`{text}`"),
            None => "this value".to_string(),
        };
        let read = outer.and_then(|o| match &o.kind {
            ExprKind::Count(_) => Some("count".to_string()),
            ExprKind::ListFn { kind, .. } => Some(kind.name().to_string()),
            _ => self
                .render(o)
                .rsplit('.')
                .next()
                .filter(|name| !name.is_empty() && *name != "…")
                .map(str::to_string),
        });
        let message = match read {
            Some(name) => format!(
                "{what} would vanish here: only its `{name}` is read, and it's never given to anyone."
            ),
            None => {
                format!("{what} would vanish here: it is only read, and never given to anyone.")
            }
        };
        let d = Diagnostic::error("P0706", at, message)
            .help("keep it with `let`, read it there, and hand it on");
        self.say(2, at, d);
    }

    /// The code at `r` as written, when it is short and on one line.
    fn written(&self, r: TextRange) -> Option<String> {
        let code = self.b.code?;
        let text: String = code
            .descendant_tokens()
            .into_iter()
            .filter(|t| t.range.start >= r.start && t.range.end <= r.end)
            .map(|t| t.text.as_str())
            .collect();
        let text = text.trim();
        (!text.is_empty() && text.len() <= 48 && !text.contains('\n')).then(|| text.to_string())
    }

    /// `v` is handed over, `to` whom, at `at`.
    fn take(&mut self, v: Val, to: Option<String>, at: TextRange) {
        let (id, path, range) = match v {
            Val::Place(id, path, range) => (id, path, range),
            Val::Look(s) => return self.handed_look(&s, "it", to, at),
            _ => return,
        };
        if self.closure > 0 {
            let place = self.place_text(id, &path);
            let what = match self.guard {
                true => "a `where` only tests",
                false => "a closure only computes",
            };
            self.say(
                5,
                range,
                Diagnostic::error(
                    "P0725",
                    range,
                    format!("{what}: `{place}` can't be handed over in it"),
                ),
            );
            self.closure_took.push((id, path, at));
            return;
        }
        for k in self.under(id, &path) {
            match self.get(&k) {
                Some(State::Held) => {
                    self.took.push((k.clone(), State::Held));
                    self.set(k, State::Given(Gift { at, to: to.clone() }));
                    self.spend(range);
                }
                Some(State::Given(g)) => self.gone(id, &path, range, &g, None),
                Some(State::Maybe(g)) => {
                    self.maybe(id, &path, range, &g);
                    self.set(k, State::Given(g));
                }
                Some(State::Look(s)) => {
                    let place = self.place_text(id, &path);
                    self.handed_look(&s, &place, to.clone(), range);
                }
                Some(State::Empty) | None => {}
            }
        }
    }

    /// `v` is changed where it is, `how` (`split`), at `at`: a look can't be. Whether
    /// it was one.
    fn changed_look(&mut self, v: &Val, how: &str, at: TextRange) -> bool {
        let s = match v {
            Val::Look(s) => s.clone(),
            Val::Place(id, path, _) => {
                let mut under = self.under(*id, path).into_iter();
                match under.find_map(|k| self.get(&k)) {
                    Some(State::Look(s)) => s,
                    _ => return false,
                }
            }
            _ => return false,
        };
        let what = self.written(at).unwrap_or_else(|| "it".into());
        let d = if let Some(f) = &s.of_fn {
            Diagnostic::error(
                "P0720",
                at,
                format!("`{what}` is {how} here, but {f}, which reads what it is given and changes nothing."),
            )
            .help("Change it where the value is held, outside that function.")
        } else {
            let (m, k, value) = (&s.map, &s.key, &s.value);
            let (read, out) = match &s.list {
                Some(read) => (read.clone(), format!("{m}.remove(at: {k})")),
                None => (format!("{m}[{k}]"), format!("{m}.remove({k})")),
            };
            Diagnostic::error(
                "P0720",
                at,
                format!("`{read}` only gives a look at the {value}, but `{what}` is {how} here."),
            )
            .help(format!(
                "A look can be read, not changed. Take the {value} out with `{out}`, change it, and put it back."
            ))
        };
        self.say(0, at, d);
        true
    }

    /// P0720: the amount a unit's var keeps, read whole as a value (`eat(v)`,
    /// `v.merge(w)`): it stays in its var, and `split` takes some of it out.
    fn whole_conserved(&mut self, var: usize, at: TextRange) {
        let name = &self.b.unit.vars[var].name;
        let d = Diagnostic::error(
            "P0720",
            at,
            format!("`{name}` stays in its var: only what `split` takes out of it is handed on."),
        )
        .help(format!(
            "`{name}.split(n)` takes `n` out, and `{name}.split({name}.value)` all of it; `{name}.value` says how much it holds."
        ));
        self.say(0, at, d);
    }

    /// a1: a look, or a part of one, handed over.
    fn handed_look(&mut self, s: &Source, place: &str, to: Option<String>, at: TextRange) {
        let point = s.name.unwrap_or(at);
        let handed = match &to {
            Some(w) => format!("is handed to {w} below"),
            None => "is handed over below".into(),
        };
        // A struct's function's parameter: read, never handed on.
        if let Some(f) = &s.of_fn {
            let message = match &to {
                Some(w) => format!(
                    "`{place}` is given to {w} here, but {f}, which reads what it is given and changes nothing."
                ),
                None => format!(
                    "`{place}` is handed over here, but {f}, which reads what it is given and changes nothing."
                ),
            };
            let d = Diagnostic::error("P0720", at, message).help(
                "Hand it on where the value is held, outside that function: a function of what holds it can take it.",
            );
            return self.say(0, at, d);
        }
        let (m, k, value) = (&s.map, &s.key, &s.value);
        // An item of a list of unique values: `remove(at:)` takes it out [B7].
        if let Some(read) = &s.list {
            let message =
                format!("`{read}` only gives a look at the {value}, but `{place}` {handed}.");
            let help = format!(
                "A look can be read, not handed over. Take the {value} out with `{m}.remove(at: {k})`, in a `var` list."
            );
            let mut d = Diagnostic::error("P0720", point, message).help(help);
            if let Some(index) = s.index {
                d = d.fix(
                    format!("Use {m}.remove(at: {k})"),
                    index,
                    format!("{m}.remove(at: {k})"),
                );
            }
            return self.say(0, point, d);
        }
        let message =
            format!("`{m}[{k}]` only gives a look at the {value}, but `{place}` {handed}.");
        let help = format!(
            "A look can be read, not handed over. Take the {value} out with `{m}.remove({k})`. If {} fails, it goes back automatically.",
            self.what_fails()
        );
        let mut d = Diagnostic::error("P0720", point, message).help(help);
        if let Some(index) = s.index {
            d = d.fix(
                format!("Use {m}.remove({k})"),
                index,
                format!("{m}.remove({k})"),
            );
        }
        self.say(0, point, d);
    }

    /// a3: a given place used.
    fn gone(
        &mut self,
        id: LocalId,
        path: &[usize],
        range: TextRange,
        g: &Gift,
        outer: Option<&Expr>,
    ) {
        self.spend(range);
        // In a loop, given on an earlier turn.
        if self.in_loop_since(id, g.at) {
            return self.every_turn(id, path, range);
        }
        let place = self.place_text(id, path);
        let at = last_name(range, &self.place_last(id, path));
        // A `defer` runs last, whatever is written after it.
        let given = match (&g.to, g.at.start > range.start) {
            (Some(w), false) => format!("was given to {w} above"),
            (None, false) => "was handed over above".into(),
            (Some(w), true) => format!("is given to {w} before this `defer` runs"),
            (None, true) => "is handed over before this `defer` runs".into(),
        };
        let read = outer.map_or(place.clone(), |e| self.render(e));
        let earlier = self
            .reads
            .iter()
            .find(|(_, text, pos)| *text == read && *pos < g.at.start)
            .cloned();
        let mut d = Diagnostic::error(
            "P0721",
            at,
            format!("`{place}` {given}, so it can't be used here."),
        );
        match earlier {
            Some((name, text, _)) => {
                let fix = if self.returning { "Return" } else { "Use" };
                d = d
                    .help(format!(
                        "Read what you need before handing it over, as `let {name} = {text}` does."
                    ))
                    .fix(
                        format!("{fix} {name}"),
                        outer.map_or(range, |e| e.range),
                        name.clone(),
                    );
            }
            None => {
                let name = read.rsplit('.').next().unwrap_or(&read).to_string();
                d = d.help(format!(
                    "Read what you need before handing it over: `let {name} = {read}` on a line before it."
                ));
            }
        }
        self.say(1, self.local(id).range, d);
    }

    /// A place given on one branch, used after.
    fn maybe(&mut self, id: LocalId, path: &[usize], range: TextRange, g: &Gift) {
        self.spend(range);
        if self.in_loop_since(id, g.at) {
            return self.every_turn(id, path, range);
        }
        let place = self.place_text(id, path);
        let at = last_name(range, &self.place_last(id, path));
        self.say(
            1,
            self.local(id).range,
            Diagnostic::error(
                "P0722",
                at,
                format!("`{place}` might be gone here: it was given away on one branch above."),
            ),
        );
    }

    /// Whether `id` was declared outside the innermost loop and given inside it.
    fn in_loop_since(&self, id: LocalId, given: TextRange) -> bool {
        let Some(l) = self.loops.last() else {
            return false;
        };
        let declared = self.local(id).range;
        given.start >= l.range.start
            && given.end <= l.range.end
            && !(declared.start >= l.range.start && declared.end <= l.range.end)
    }

    fn every_turn(&mut self, id: LocalId, path: &[usize], range: TextRange) {
        let place = self.place_text(id, path);
        let at = last_name(range, &self.place_last(id, path));
        self.say(
            1,
            self.local(id).range,
            Diagnostic::error(
                "P0723",
                at,
                format!("`{place}` is given on every turn of the loop, but there is only one."),
            )
            .help("hand it over once, after the loop, or break out of the loop when it is given"),
        );
    }

    /// A way out of the scopes from `depth` in, at `at`: what they hold would vanish.
    fn way_out(&mut self, depth: usize, at: TextRange) {
        self.way_out_in(depth, at, None);
    }

    /// [`Self::way_out`] at the end of `stmts`, the scope's own statements: a value
    /// held there vanishes where nothing can hand it on any more, the first
    /// statement after the last that names it (`b3`'s `tell`), when one comes
    /// after; else at `at`, the way out.
    fn way_out_in(&mut self, depth: usize, at: TextRange, stmts: Option<&[Stmt]>) {
        if self.flow.is_none() {
            return;
        }
        self.run_defers(depth);
        let locals: Vec<LocalId> = self.scopes[depth.min(self.scopes.len())..]
            .iter()
            .flat_map(|s| s.locals.iter())
            .copied()
            .collect();
        for id in locals {
            for k in self.under(id, &[]) {
                let held = match self.get(&k) {
                    Some(State::Held) => true,
                    Some(State::Maybe(_)) => false,
                    _ => continue,
                };
                let place = self.place_text(id, &k.1);
                let message = if held {
                    format!("`{place}` would vanish here: it's never given to anyone.")
                } else {
                    format!(
                        "`{place}` might vanish here: it's given away on one branch above but not on the other."
                    )
                };
                let help = match self.local(id).ty {
                    Ty::Conserved(_) => {
                        "Give it with a call that takes it, merge it into a var, or `burn(\"…\")` it on purpose."
                    }
                    Ty::List(_) => {
                        "Loop over it and hand each value on, give it to a function that takes it, or return it."
                    }
                    _ => "Give it with a call that takes it, put it in a map, or return it.",
                }
                .to_string();
                let after = stmts.and_then(|s| self.after_last_mention(s, id));
                let here = after.map_or(at, |(head, _)| head);
                let mut d = Diagnostic::error("P0706", here, message).help(help);
                // An item stack and a player in reach: give it to them [B7].
                if held
                    && k.1.is_empty()
                    && self.local(id).ty.is_unique_host()
                    && let Some((_, stmt)) = after
                    && let Some(player) = self.player_before(stmt.start)
                {
                    let receive = format!("{player}.receive({place})");
                    d = d.help(format!(
                        "Give it with `{receive}`, or `burn(\"…\")` it on purpose."
                    ));
                    if let Some((line_start, indent)) = self.line_of(stmt.start) {
                        d = d.fix(
                            format!("Give the {place}"),
                            TextRange::empty(line_start),
                            format!("{indent}{receive}\n"),
                        );
                    }
                }
                self.say(1, self.local(id).range, d);
            }
        }
    }

    /// What the `defer`s of the scopes from `depth` in do on the way out: the last
    /// reached first, the innermost scope's before those around it.
    fn run_defers(&mut self, depth: usize) {
        let defers: Vec<_> = self.scopes[depth.min(self.scopes.len())..]
            .iter()
            .rev()
            .flat_map(|s| s.defers.iter().rev().cloned())
            .collect();
        for (body, range) in defers {
            self.statements(&body, range);
        }
    }

    /// The flow without the locals of the scopes from `depth` in.
    fn without_scopes(&self, depth: usize) -> Option<Flow> {
        let mut f = self.flow.clone()?;
        for s in &self.scopes[depth.min(self.scopes.len())..] {
            f.retain(|(l, _), _| !s.locals.contains(l));
        }
        Some(f)
    }

    fn close_scope(&mut self, at: TextRange) {
        let depth = self.scopes.len() - 1;
        self.way_out(depth, at);
        self.flow = self.without_scopes(depth);
        self.scopes.pop();
    }

    /// [`Self::close_scope`] of a scope whose statements are `stmts`.
    fn close_scope_in(&mut self, stmts: &[Stmt], at: TextRange) {
        let depth = self.scopes.len() - 1;
        self.way_out_in(depth, at, Some(stmts));
        self.flow = self.without_scopes(depth);
        self.scopes.pop();
    }

    /// The statement after the last of `stmts` that names `id`, when one comes
    /// after it: where in it a mistake is said (a call's name, or its first word),
    /// and the statement.
    fn after_last_mention(&self, stmts: &[Stmt], id: LocalId) -> Option<(TextRange, TextRange)> {
        let mentions = |s: &Stmt| {
            let mut found = false;
            walk(std::slice::from_ref(s), &mut |n| {
                match n {
                    Node::Expr(e) if matches!(e.kind, ExprKind::Local(l) if l == id) => {
                        found = true
                    }
                    Node::Stmt(Stmt::Let { local, .. }) if *local == id => found = true,
                    Node::Stmt(Stmt::Assign {
                        place: Place::Local(l),
                        ..
                    }) if *l == id => found = true,
                    _ => {}
                }
                !found
            });
            found
        };
        let last = stmts.iter().rposition(mentions)?;
        let next = stmts.get(last + 1)?.range();
        Some((self.head(next), next))
    }

    /// Where a statement is named: a call's function (`tell` of
    /// `player.tell("Picked!")`), else its first word.
    fn head(&self, r: TextRange) -> TextRange {
        let Some(code) = self.b.code else { return r };
        let tokens: Vec<&patina_syntax::SyntaxToken> = code
            .descendant_tokens()
            .into_iter()
            .filter(|t| t.range.start >= r.start && t.range.end <= r.end && !t.kind.is_trivia())
            .collect();
        let paren = tokens.iter().position(|t| t.text == "(");
        let name = paren.and_then(|p| {
            tokens[..p]
                .iter()
                .rev()
                .find(|t| t.kind == patina_syntax::SyntaxKind::Ident)
        });
        name.or(tokens.first()).map_or(r, |t| t.range)
    }

    /// A player the body has in reach before `at`: a parameter or local of the
    /// body's of type `Player`, by its name.
    fn player_before(&self, at: u32) -> Option<String> {
        self.b
            .locals
            .iter()
            .find(|l| l.ty.is_narrowed() && l.range.start < at)
            .map(|l| l.name.clone())
    }

    /// Where the line holding `at` starts, and its indent up to `at`.
    fn line_of(&self, at: u32) -> Option<(u32, String)> {
        let code = self.b.code?;
        let tokens = code.descendant_tokens();
        let start = tokens
            .iter()
            .filter(|t| {
                t.range.end <= at
                    && matches!(
                        t.kind,
                        patina_syntax::SyntaxKind::Newline | patina_syntax::SyntaxKind::LineBreak
                    )
            })
            .map(|t| t.range.end)
            .next_back()?;
        let indent: String = tokens
            .iter()
            .filter(|t| t.range.start >= start && t.range.end <= at)
            .map(|t| t.text.as_str())
            .collect();
        Some((start, indent))
    }

    /// The statements of a block of code, in a scope of their own, closed at the last
    /// of them (at `at` when there is none).
    fn statements(&mut self, stmts: &[Stmt], at: TextRange) {
        self.scopes.push(Scope::default());
        for s in stmts {
            self.stmt(s);
        }
        self.close_scope_in(stmts, stmts.last().map_or(at, Stmt::range));
    }

    /// A wait ends the run: nothing may be held across it.
    fn wait_check(&mut self, at: TextRange) {
        self.roll_left(at, "waits");
        let Some(f) = &self.flow else { return };
        let held: Vec<(LocalId, Vec<usize>)> = f
            .iter()
            .filter(|(_, s)| matches!(s, State::Held | State::Maybe(_)))
            .map(|(k, _)| k.clone())
            .collect();
        for (id, path) in held {
            let place = self.place_text(id, &path);
            self.say(
                1,
                self.local(id).range,
                Diagnostic::error(
                    "P0724",
                    at,
                    format!("`{place}` is held across this wait, and a wait ends the run: hand it on before waiting."),
                )
                .help("what a run holds is handed on before the run ends: give it, put it in a var or a map, or wait first"),
            );
        }
    }

    /// P0726: code inside a loop over a roll's stacks that `does` (returns, breaks
    /// out, waits) while stacks are still to come [B7; blocks-1b].
    fn roll_left(&mut self, at: TextRange, does: &str) {
        let Some((_, whose)) = self.rolls.last() else {
            return;
        };
        if self.flow.is_none() {
            return;
        }
        let d = Diagnostic::error(
            "P0726",
            at,
            format!("this {does} while {whose} still has unique values to hand on: each one would vanish"),
        )
        .help("hand each value on in its turn and let the loop end: put what comes after the loop, or test before rolling");
        self.say(2, at, d);
    }

    /// Parts of a `T?` place on the path where it is none.
    fn emptied(&mut self, v: &Val) {
        if let Val::Place(id, path, _) = v {
            for k in self.under(*id, path) {
                self.set(k, State::Empty);
            }
        }
    }

    /// The flow where the call that took `taken` failed: what it took is back.
    /// How many ways the call `e` can fail: its error's cases. None for anything
    /// that is not a call that can fail.
    fn failure_cases(&self, e: &Expr) -> Option<usize> {
        let fails = match &e.kind {
            ExprKind::Call { fails, .. } | ExprKind::RemoteCall { fails, .. } => *fails,
            ExprKind::HostCall { binding, .. } => {
                self.cx.prelude.binding(*binding).and_then(|m| m.fails)
            }
            ExprKind::ConservedVar {
                op: ConservedUse::Split,
                ..
            } => self
                .cx
                .prelude
                .role_ty(patina_host::roles::TypeRole::ConservedError),
            _ => None,
        }?;
        match fails {
            Ty::Enum(i) => self
                .cx
                .prelude
                .enums
                .get(usize::from(i))
                .map(|e| e.cases.len()),
            Ty::Payload(p) => Some(p.cases.len()),
            _ => None,
        }
    }

    fn given_back(&self, taken: &[((LocalId, Vec<usize>), State)]) -> Option<Flow> {
        let mut f = self.flow.clone()?;
        for (k, st) in taken {
            if f.contains_key(k) {
                f.insert(k.clone(), st.clone());
            }
        }
        Some(f)
    }

    /// A value the expression leaves behind: handed over where unique, else read.
    fn consume(&mut self, v: Val, ty: Ty, at: TextRange) {
        if ty.is_unique() {
            self.take(v, None, at);
        } else {
            self.read(&v, None);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { local, init, range } => {
                let v = self.value(init);
                if !init.ty.is_unique() {
                    let text = self.render(init);
                    if !text.contains('…') {
                        self.reads
                            .push((self.local(*local).name.clone(), text, range.start));
                    }
                    self.read(&v, None);
                }
                self.bind(*local, v, init.range);
            }
            Stmt::Assign {
                place,
                value,
                range,
                ..
            } => {
                let v = self.value(value);
                match place {
                    // `drops[0] = one`: the list stays, and its item there is said
                    // to vanish where the value is worked out (`ListSet`).
                    Place::Local(id)
                        if value.ty.is_unique()
                            && !matches!(value.kind, ExprKind::ListSet { .. }) =>
                    {
                        // What it held is gone with the new value.
                        for k in self.under(*id, &[]) {
                            let place = self.place_text(*id, &k.1);
                            let message = match self.get(&k) {
                                Some(State::Held) => format!(
                                    "`{place}` would vanish here: it's never given to anyone."
                                ),
                                Some(State::Maybe(_)) => format!(
                                    "`{place}` might vanish here: it's given away on one branch above but not on the other."
                                ),
                                _ => continue,
                            };
                            self.say(
                                1,
                                self.local(*id).range,
                                Diagnostic::error("P0706", *range, message),
                            );
                        }
                        self.bind(*id, v, *range);
                    }
                    Place::Var(i) if value.ty.is_unique() => {
                        let to = Some(format!("`{}`", self.b.unit.vars[*i].name));
                        self.take(v, to, value.range);
                    }
                    _ => self.read(&v, None),
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                range,
            } => {
                let c = self.value(cond);
                self.read(&c, None);
                let before = self.flow.clone();
                self.statements(then, *range);
                let a = self.flow.take();
                self.flow = before;
                self.statements(otherwise, *range);
                self.flow = merge(a, self.flow.take());
            }
            Stmt::Expr(e) => {
                let v = self.value(e);
                match v {
                    Val::Fresh | Val::Made(_) if e.ty.is_unique() => {
                        let text = self.render(e);
                        let what = if text.contains('…') {
                            "this value".to_string()
                        } else {
                            format!("`{text}`")
                        };
                        self.say(
                            2,
                            e.range,
                            Diagnostic::error(
                                "P0706",
                                e.range,
                                format!("{what} would vanish here: it's never given to anyone."),
                            )
                            .help("keep it with `let`, and hand it on"),
                        );
                    }
                    v => self.read(&v, None),
                }
            }
            Stmt::Emit { args, .. } => {
                for a in args {
                    let v = self.value(a);
                    self.consume(v, a.ty, a.range);
                }
            }
            Stmt::Return { value, range } => {
                self.roll_left(*range, "returns");
                if let Some(x) = value {
                    self.returning = true;
                    let v = self.value(x);
                    if x.ty.is_unique() {
                        self.take(v, Some("the caller".into()), x.range);
                    } else {
                        self.read(&v, None);
                    }
                    self.returning = false;
                }
                self.way_out(0, *range);
                self.flow = None;
            }
            Stmt::Fail { values, .. } => {
                for x in values {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                // A failed run is undone: it holds nothing [A2].
                self.flow = None;
            }
            Stmt::While {
                cond,
                body,
                step,
                range,
            } => self.run_loop(*range, Some(cond), &[], body, step),
            Stmt::Break { range } | Stmt::Continue { range } => {
                if matches!(s, Stmt::Break { .. })
                    && self
                        .rolls
                        .last()
                        .is_some_and(|(k, _)| *k + 1 == self.loops.len())
                {
                    self.roll_left(*range, "breaks out");
                }
                let Some(depth) = self.loops.last().map(|l| l.depth) else {
                    self.flow = None;
                    return;
                };
                self.way_out(depth, *range);
                let f = self.without_scopes(depth);
                if let Some(l) = self.loops.last_mut() {
                    match s {
                        Stmt::Break { .. } => l.breaks.push(f),
                        _ => l.conts.push(f),
                    }
                }
                self.flow = None;
            }
            Stmt::For {
                local,
                items,
                body,
                range,
            } => {
                for x in items {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                self.run_loop(*range, None, &[(*local, Val::Plain)], body, &[]);
            }
            Stmt::ForIn {
                local,
                list,
                body,
                range,
            } => {
                let v = self.value(list);
                // A roll's stacks, or a list of them a local keeps: the loop takes
                // the list, and each item is the turn's to hand on [B7; blocks-1b].
                let spends = list.ty.is_unique() && !matches!(v, Val::Look(_));
                let named = self.cx.dialect.list_named(self.cx.prelude, list);
                let whose = match (&v, named) {
                    (_, Some(name)) => name.to_string(),
                    (Val::Place(id, path, _), None) => {
                        format!("`{}`", self.place_text(*id, path))
                    }
                    (_, None) => "its list".to_string(),
                };
                let item = match &v {
                    Val::Look(s) => Val::Look(s.clone()),
                    _ if spends => Val::Fresh,
                    _ => Val::Plain,
                };
                if spends {
                    self.take(v, Some("a loop".into()), list.range);
                    self.rolls.push((self.loops.len(), whose));
                } else {
                    self.read(&v, None);
                }
                self.run_loop(*range, None, &[(*local, item)], body, &[]);
                if spends {
                    self.rolls.pop();
                }
            }
            // A map value holds nothing unique [lang-core-2].
            Stmt::ForMapAt {
                key,
                value,
                map,
                body,
                range,
            } => {
                let v = self.value(map);
                self.read(&v, None);
                self.run_loop(
                    *range,
                    None,
                    &[(*key, Val::Plain), (*value, Val::Plain)],
                    body,
                    &[],
                );
            }
            Stmt::MapSet {
                var, key, value, ..
            } => {
                let k = self.value(key);
                self.read(&k, None);
                let v = self.value(value);
                if value.ty.is_unique() {
                    let to = Some(format!("`{}`", self.b.unit.vars[*var].name));
                    self.take(v, to, value.range);
                } else {
                    self.read(&v, None);
                }
            }
            Stmt::ForMap {
                key,
                value,
                var,
                body,
                range,
            } => {
                let ty = self.local(*value).ty;
                let item = if ty.is_unique() {
                    Val::Look(Rc::new(Source {
                        map: self.b.unit.vars[*var].name.clone(),
                        key: self.local(*key).name.clone(),
                        value: words(&ty.name(&self.cx)),
                        name: None,
                        index: None,
                        of_fn: None,
                        list: None,
                    }))
                } else {
                    Val::Plain
                };
                self.run_loop(
                    *range,
                    None,
                    &[(*key, Val::Plain), (*value, item)],
                    body,
                    &[],
                );
            }
            // What a `defer` runs runs on each way out of its block: followed there
            // ([`Self::run_defers`]).
            Stmt::Defer { body, range } => {
                if self.flow.is_some()
                    && let Some(s) = self.scopes.last_mut()
                {
                    s.defers.push((body.as_slice().into(), *range));
                }
            }
            Stmt::IfLet {
                local,
                value,
                then,
                otherwise,
                range,
                ..
            } => {
                let v = self.value(value);
                let before = self.flow.clone();
                self.scopes.push(Scope::default());
                self.bind(*local, v.clone(), value.range);
                for s in then {
                    self.stmt(s);
                }
                self.close_scope(then.last().map_or(*range, Stmt::range));
                let a = self.flow.take();
                self.flow = before;
                self.emptied(&v);
                self.statements(otherwise, *range);
                self.flow = merge(a, self.flow.take());
            }
            Stmt::Context { body, range, .. } => self.statements(body, *range),
        }
    }

    /// A loop: its body once; when that changes what is held at its top, again
    /// until it stops changing, quietly, then once more, saying what it finds. A
    /// loop that hands nothing over runs its body once here, however deep it nests.
    fn run_loop(
        &mut self,
        range: TextRange,
        cond: Option<&Expr>,
        names: &[(LocalId, Val)],
        body: &[Stmt],
        step: &[Stmt],
    ) {
        let entry = self.flow.clone();
        let (back, exit) = self.turn(range, &entry, cond, names, body, step);
        let mut head = merge(entry.clone(), back);
        if head == entry {
            self.flow = exit;
            return;
        }
        self.quiet += 1;
        for _ in 0..4 {
            let (back, _) = self.turn(range, &head, cond, names, body, step);
            let next = merge(entry.clone(), back);
            if next == head {
                break;
            }
            head = next;
        }
        self.quiet -= 1;
        let (_, exit) = self.turn(range, &head, cond, names, body, step);
        self.flow = exit;
    }

    /// One turn of a loop from `head`: what comes back to the top, and what leaves.
    fn turn(
        &mut self,
        range: TextRange,
        head: &Option<Flow>,
        cond: Option<&Expr>,
        names: &[(LocalId, Val)],
        body: &[Stmt],
        step: &[Stmt],
    ) -> (Option<Flow>, Option<Flow>) {
        self.flow = head.clone();
        if let Some(c) = cond {
            let v = self.value(c);
            self.read(&v, None);
        }
        let done = self.flow.clone();
        self.loops.push(Loop {
            range,
            depth: self.scopes.len(),
            breaks: Vec::new(),
            conts: Vec::new(),
        });
        self.scopes.push(Scope::default());
        for (id, v) in names {
            self.bind(*id, v.clone(), range);
        }
        for s in body {
            self.stmt(s);
        }
        self.close_scope(body.last().map_or(range, Stmt::range));
        let l = self.loops.pop().expect("the loop");
        let mut back = self.flow.take();
        for c in l.conts {
            back = merge(back, c);
        }
        self.flow = back;
        for s in step {
            self.stmt(s);
        }
        let back = self.flow.take();
        let mut exit = done;
        for b in l.breaks {
            exit = merge(exit, b);
        }
        (back, exit)
    }

    /// What `e` gives, with what it reads and hands over on the way: a unique value
    /// it makes is `Made` where it is written, so a read of it alone is said there.
    #[inline]
    fn value(&mut self, e: &Expr) -> Val {
        match self.value_in(e) {
            Val::Fresh if e.ty.is_unique() => Val::Made(e.range),
            v => v,
        }
    }

    /// A list's item [rung 16]: the list read, then the index. Its own frame, so the
    /// recursion through `value` stays small (call K).
    #[inline(never)]
    fn value_in(&mut self, e: &Expr) -> Val {
        let fresh = |ty: Ty| {
            if ty.is_unique() {
                Val::Fresh
            } else {
                Val::Plain
            }
        };
        match &e.kind {
            ExprKind::Local(id) => Val::Place(*id, Vec::new(), e.range),
            ExprKind::Field { base, index } => match self.value(base) {
                Val::Place(id, mut path, _) => {
                    path.push(*index);
                    Val::Place(id, path, e.range)
                }
                Val::Look(s) => Val::Look(s),
                // A plain field of a value made here: the value is only read.
                made @ Val::Made(_) if !e.ty.is_unique() => {
                    self.read(&made, Some(e));
                    Val::Plain
                }
                // One unique part of a value made here: what else it holds is lost.
                Val::Made(at) if parts(base.ty).iter().any(|p| p.first() != Some(index)) => {
                    self.only_read(at, Some(e));
                    Val::Fresh
                }
                _ => fresh(e.ty),
            },
            ExprKind::None => Val::Empty,
            ExprKind::Some(x) | ExprKind::There(x) => self.value(x),
            ExprKind::HostCall {
                binding,
                receiver,
                args,
                ..
            } => {
                let rv = self.value(receiver);
                // `stack.burn(reason)`: the stack is handed to the sink [B7].
                let burns = receiver.ty.is_unique_host()
                    && self
                        .cx
                        .prelude
                        .binding(*binding)
                        .is_some_and(|m| m.name == "burn");
                if burns {
                    self.take(rv, None, receiver.range);
                } else {
                    self.read(&rv, args.is_empty().then_some(e));
                }
                let whom = self.whom(receiver);
                for (i, a) in args.iter().enumerate() {
                    let look = self
                        .cx
                        .prelude
                        .binding(*binding)
                        .and_then(|m| m.params.get(i))
                        .is_some_and(|p| p.look);
                    let v = self.value(a);
                    if look || !a.ty.is_unique() {
                        self.read(&v, None);
                    } else {
                        self.take(v, whom.clone(), a.range);
                    }
                }
                fresh(e.ty)
            }
            ExprKind::Call {
                unit, args, waits, ..
            } => {
                // A struct's own function reads what it is given, the struct among
                // it (dec:621-627).
                let reads = self.cx.units.get(usize::from(*unit)).is_some_and(|c| {
                    matches!(
                        c.holder,
                        crate::items::Holder::Struct(_) | crate::items::Holder::Free
                    )
                });
                if reads {
                    for a in args {
                        let v = self.value(a);
                        self.read(&v, None);
                    }
                } else {
                    self.args(args, None);
                }
                if waits.is_some() {
                    self.wait_check(e.range);
                }
                fresh(e.ty)
            }
            ExprKind::RemoteCall { entity, args, .. } => {
                let v = self.value(entity);
                self.read(&v, None);
                let whom = self.whom(entity);
                self.args(args, whom);
                fresh(e.ty)
            }
            ExprKind::TraitCall { thing, args, .. } => {
                let v = self.value(thing);
                self.read(&v, None);
                self.args(args, None);
                fresh(e.ty)
            }
            ExprKind::StrOp { s, arg, .. } => {
                let v = self.value(s);
                self.read(&v, None);
                if let Some(a) = arg {
                    let v = self.value(a);
                    self.read(&v, None);
                }
                Val::Plain
            }
            ExprKind::AddUnit { entity, .. } | ExprKind::Print { text: entity, .. } => {
                let v = self.value(entity);
                self.read(&v, None);
                Val::Plain
            }
            // `out.add(q)`: the item goes into the list the run keeps.
            ExprKind::ListAdd { local, item } => {
                self.read(&Val::Place(*local, Vec::new(), e.range), None);
                let v = self.value(item);
                if item.ty.is_unique() {
                    self.take(v, None, item.range);
                } else {
                    self.read(&v, None);
                }
                Val::Plain
            }
            // A task runs later, in runs of its own, or never when it is cancelled
            // first: nothing holds a unique value until then.
            ExprKind::Start { args, .. } => {
                for a in args {
                    if !a.ty.is_unique() {
                        continue;
                    }
                    let what = self
                        .written(a.range)
                        .map_or("this value".to_string(), |t| format!("`{t}`"));
                    self.say(
                        2,
                        a.range,
                        Diagnostic::error(
                            "P0724",
                            a.range,
                            format!("{what} can't be handed to a task: the task runs later, or never if it is cancelled first, and nothing holds it until then."),
                        )
                        .help("put it in a map or a var, and let the task take it out"),
                    );
                }
                self.args(args, None);
                Val::Plain
            }
            ExprKind::Mint { count, reason, .. } => {
                for x in [count, reason] {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                Val::Fresh
            }
            ExprKind::Random { low, high } => {
                for x in [low, high] {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                Val::Plain
            }
            ExprKind::ConservedVar { op, name, args, .. } => {
                let vals: Vec<Val> = args.iter().map(|a| self.value(a)).collect();
                match op {
                    ConservedUse::Merge => {
                        for (v, a) in vals.into_iter().zip(args) {
                            self.take(v, Some(format!("`{name}`")), a.range);
                        }
                        Val::Plain
                    }
                    ConservedUse::Split => {
                        vals.iter().for_each(|v| self.read(v, None));
                        Val::Fresh
                    }
                    _ => {
                        vals.iter().for_each(|v| self.read(v, None));
                        Val::Plain
                    }
                }
            }
            ExprKind::ConservedHeld { op, target, args } => {
                let t = self.value(target);
                let vals: Vec<Val> = args.iter().map(|a| self.value(a)).collect();
                match op {
                    // `into.merge(other)` keeps `into`.
                    ConservedUse::Merge => {
                        self.changed_look(&t, "merged into", target.range);
                        self.read(&t, None);
                        for (v, a) in vals.into_iter().zip(args) {
                            self.take(v, None, a.range);
                        }
                        Val::Plain
                    }
                    ConservedUse::Burn => {
                        vals.iter().for_each(|v| self.read(v, None));
                        self.take(t, None, target.range);
                        Val::Plain
                    }
                    // A split keeps the rest where it was.
                    ConservedUse::Split => {
                        let look = self.changed_look(&t, "split", target.range);
                        self.read(&t, None);
                        vals.iter().for_each(|v| self.read(v, None));
                        // What a look would have given isn't there to lose.
                        if look { Val::Plain } else { Val::Fresh }
                    }
                    ConservedUse::Value => {
                        self.read(&t, Some(e));
                        Val::Plain
                    }
                }
            }
            ExprKind::Try(x) => self.value(x),
            ExprKind::OrElse { value, default } => {
                let mark = self.took.len();
                let v = self.value(value);
                let taken: Vec<_> = self.took.drain(mark..).collect();
                let ok = self.flow.clone();
                self.flow = self.given_back(&taken);
                let d = self.value(default);
                self.consume(d, default.ty, default.range);
                self.flow = merge(ok, self.flow.take());
                match v {
                    Val::Place(..) | Val::Look(_) => v,
                    _ => fresh(e.ty),
                }
            }
            ExprKind::OrExit { value, exit } => {
                let mark = self.took.len();
                let v = self.value(value);
                let taken: Vec<_> = self.took.drain(mark..).collect();
                let ok = self.flow.clone();
                // A call that fails gives back what it took.
                self.flow = self.given_back(&taken);
                self.stmt(exit);
                self.flow = ok;
                v
            }
            ExprKind::OptOr { value, default } => {
                let v = self.value(value);
                let ok = self.flow.clone();
                self.emptied(&v);
                let d = self.value(default);
                self.consume(d, default.ty, default.range);
                self.flow = merge(ok, self.flow.take());
                match v {
                    Val::Place(..) | Val::Look(_) => v,
                    _ => fresh(e.ty),
                }
            }
            ExprKind::OptExit { value, exit } => {
                let v = self.value(value);
                let ok = self.flow.clone();
                self.emptied(&v);
                self.stmt(exit);
                self.flow = ok;
                v
            }
            ExprKind::Match { scrutinee, arms } => {
                let mark = self.took.len();
                let sv = self.value(scrutinee);
                let taken: Vec<_> = self.took.drain(mark..).collect();
                let ok = self.flow.clone();
                // A call that can fail gives back what it took; any other value's cases
                // are what it is, after all it did.
                let fails = arms.iter().any(|a| matches!(a.pat, Pat::Ok(_)))
                    || self.failure_cases(scrutinee).is_some();
                let failed = match fails {
                    true => self.given_back(&taken),
                    false => ok.clone(),
                };
                let apart = !fails && scrutinee.ty.is_unique();
                if apart && let Val::Made(at) = sv {
                    self.unnamed(at, scrutinee.ty, arms);
                }
                // `else` is what the arms before it leave: the failures not named
                // when the success has an arm, the success alone when every failure
                // is named, and either when neither.
                let has_ok = arms.iter().any(|a| matches!(a.pat, Pat::Ok(_)));
                let named: BTreeSet<u16> = arms
                    .iter()
                    .filter_map(|a| match a.pat {
                        Pat::Case(c) | Pat::CaseOf { case: c, .. } => Some(c),
                        _ => None,
                    })
                    .collect();
                let otherwise = if has_ok {
                    failed.clone()
                } else if self.failure_cases(scrutinee) == Some(named.len()) {
                    ok.clone()
                } else {
                    merge(ok.clone(), failed.clone())
                };
                let mut out: Option<Flow> = None;
                for arm in arms {
                    self.flow = match arm.pat {
                        Pat::Case(_) | Pat::CaseOf { .. } => failed.clone(),
                        Pat::Else => otherwise.clone(),
                        Pat::Ok(_) | Pat::Narrowed(_) | Pat::Bind(_) | Pat::None => ok.clone(),
                    };
                    self.scopes.push(Scope::default());
                    match &arm.pat {
                        Pat::Ok(Some(id)) => self.bind(*id, sv.clone(), scrutinee.range),
                        Pat::Narrowed(Some(id)) | Pat::Bind(Some(id)) => {
                            self.bind(*id, Val::Plain, scrutinee.range)
                        }
                        Pat::CaseOf { binds, case } => {
                            let part = match &sv {
                                Val::Look(s) => Val::Look(s.clone()),
                                _ => Val::Fresh,
                            };
                            if apart && holds_part(scrutinee.ty, *case) {
                                self.apart(&sv, scrutinee.ty, *case, binds, scrutinee.range);
                            } else if apart {
                                self.emptied(&sv);
                            }
                            for id in binds.iter().flatten() {
                                self.bind(*id, part.clone(), scrutinee.range);
                            }
                        }
                        Pat::Case(case) if apart && !holds_part(scrutinee.ty, *case) => {
                            self.emptied(&sv);
                        }
                        _ => {}
                    }
                    // A nested pattern's names: plain values (one that would be
                    // unique is refused where it is written).
                    for s in &arm.binds {
                        self.stmt(s);
                    }
                    if let Some(test) = &arm.guard {
                        self.guard(test);
                    }
                    for s in &arm.stmts {
                        self.stmt(s);
                    }
                    if let Some(v) = &arm.value {
                        let x = self.value(v);
                        self.consume(x, e.ty, v.range);
                    }
                    let at = arm
                        .value
                        .as_ref()
                        .map(|v| v.range)
                        .or(arm.stmts.last().map(Stmt::range))
                        .unwrap_or(e.range);
                    self.close_scope(at);
                    out = merge(out, self.flow.take());
                }
                self.flow = out;
                fresh(e.ty)
            }
            ExprKind::If {
                cond,
                then,
                then_value,
                otherwise,
                else_value,
            } => {
                let c = self.value(cond);
                self.read(&c, None);
                let before = self.flow.clone();
                self.scopes.push(Scope::default());
                for s in then {
                    self.stmt(s);
                }
                let v = self.value(then_value);
                self.consume(v, e.ty, then_value.range);
                self.close_scope(then_value.range);
                let a = self.flow.take();
                self.flow = before;
                self.scopes.push(Scope::default());
                for s in otherwise {
                    self.stmt(s);
                }
                let v = self.value(else_value);
                self.consume(v, e.ty, else_value.range);
                self.close_scope(else_value.range);
                self.flow = merge(a, self.flow.take());
                fresh(e.ty)
            }
            ExprKind::Wait(w) => {
                match &w.kind {
                    WaitKind::Time(x) | WaitKind::Until(x) => {
                        let v = self.value(x);
                        self.read(&v, None);
                        self.wait_check(e.range);
                    }
                    WaitKind::Job(call) => {
                        let v = self.value(call);
                        self.read(&v, None);
                        self.wait_check(e.range);
                    }
                    WaitKind::Event(ev) => {
                        for x in ev.on.iter().chain(&ev.limit) {
                            let v = self.value(x);
                            self.read(&v, None);
                        }
                        self.wait_check(e.range);
                    }
                    WaitKind::First(arms) => {
                        for arm in arms {
                            match &arm.trigger {
                                Trigger::Time(x) | Trigger::Until(x) => {
                                    let v = self.value(x);
                                    self.read(&v, None);
                                }
                                Trigger::Event(ev) => {
                                    if let Some(x) = &ev.on {
                                        let v = self.value(x);
                                        self.read(&v, None);
                                    }
                                }
                                Trigger::Call(c) => {
                                    if let ExprKind::Call { args, .. } = &c.kind {
                                        self.args(args, None);
                                    }
                                }
                            }
                        }
                        self.wait_check(e.range);
                        let before = self.flow.clone();
                        let mut out = None;
                        for arm in arms {
                            self.flow = before.clone();
                            self.scopes.push(Scope::default());
                            for s in &arm.stmts {
                                self.stmt(s);
                            }
                            if let Some(v) = &arm.value {
                                let x = self.value(v);
                                self.consume(x, e.ty, v.range);
                            }
                            self.close_scope(arm.stmts.last().map_or(e.range, Stmt::range));
                            out = merge(out, self.flow.take());
                        }
                        self.flow = out;
                    }
                }
                fresh(e.ty)
            }
            ExprKind::StructLit { fields, order } => {
                let to = match e.ty {
                    Ty::Struct(s) => Some(format!("a {}", words(&s.name))),
                    _ => None,
                };
                for i in order {
                    let f = &fields[*i];
                    let v = self.value(f);
                    if f.ty.is_unique() {
                        self.take(v, to.clone(), f.range);
                    } else {
                        self.read(&v, None);
                    }
                }
                fresh(e.ty)
            }
            ExprKind::MapKey { op, var, key } => {
                let k = self.value(key);
                self.read(&k, None);
                match op {
                    MapOp::Get if e.ty.is_unique() => {
                        let map = self.b.unit.vars[*var].name.clone();
                        let value = match self.b.unit.vars[*var].ty {
                            Ty::Map(kv) => words(&kv.1.name(&self.cx)),
                            _ => "value".into(),
                        };
                        let name = TextRange::new(
                            e.range.start,
                            (e.range.start + map.len() as u32).min(e.range.end),
                        );
                        Val::Look(Rc::new(Source {
                            key: self.render(key),
                            map,
                            value,
                            name: Some(name),
                            index: Some(e.range),
                            of_fn: None,
                            list: None,
                        }))
                    }
                    MapOp::Remove => fresh(e.ty),
                    _ => Val::Plain,
                }
            }
            ExprKind::MapAll { op, var } => match (op, self.b.unit.vars[*var].ty) {
                (MapAll::Values, Ty::Map(kv)) if kv.1.is_unique() => Val::Look(Rc::new(Source {
                    map: self.b.unit.vars[*var].name.clone(),
                    key: "…".into(),
                    value: words(&kv.1.name(&self.cx)),
                    name: None,
                    index: None,
                    of_fn: None,
                    list: None,
                })),
                _ => Val::Plain,
            },
            ExprKind::ListFn {
                kind,
                list,
                param,
                arg,
            } => {
                let lv = self.value(list);
                self.read(&lv, matches!(lv, Val::Made(_)).then_some(e));
                // An item of a list of unique values is a look [B7].
                let look = list.ty.is_unique().then(|| {
                    let m = self.render(list);
                    let key = match kind {
                        ListFn::First => "0".to_string(),
                        ListFn::Last => format!("{m}.count - 1"),
                        _ => "i".to_string(),
                    };
                    self.list_look(list, format!("{m}.{}", kind.name()), key, None, e.range)
                });
                match (param, arg) {
                    (Some(p), Some(a)) => {
                        // A closure computes only: it reads, and hands nothing over.
                        let saved = self.flow.clone();
                        self.closure += 1;
                        let guard = std::mem::take(&mut self.guard);
                        self.scopes.push(Scope::default());
                        let item = match (&lv, &look) {
                            (Val::Look(s), _) => Val::Look(s.clone()),
                            (_, Some(l)) => l.clone(),
                            _ => Val::Plain,
                        };
                        self.bind(*p, item, a.range);
                        let v = self.value(a);
                        self.read(&v, None);
                        self.scopes.pop();
                        self.closure -= 1;
                        self.guard = guard;
                        self.flow = saved;
                        self.closure_gave();
                    }
                    (None, Some(a)) => {
                        let v = self.value(a);
                        self.read(&v, None);
                    }
                    _ => {}
                }
                match (kind, &lv, look) {
                    (
                        ListFn::First | ListFn::Last | ListFn::MaxBy | ListFn::MinBy,
                        Val::Look(s),
                        _,
                    ) => Val::Look(s.clone()),
                    (ListFn::First | ListFn::Last | ListFn::MaxBy | ListFn::MinBy, _, Some(l)) => l,
                    _ => Val::Plain,
                }
            }
            // `k?.destroy()`: what the chain does with the value there it does with
            // `k`.
            ExprKind::OptChain { value, local, then } => {
                let v = self.value(value);
                self.scopes.push(Scope::default());
                let whole = match &v {
                    Val::Look(s) => Val::Look(s.clone()),
                    _ => Val::Fresh,
                };
                let before = self.flow.clone();
                self.bind(*local, whole, value.range);
                let mut t = self.value(then);
                // A unique part of it, given by the chain: the value is taken apart.
                if let Val::Place(id, path, at) = &t
                    && id == local
                    && e.ty.is_unique()
                {
                    let (path, at) = (path.clone(), *at);
                    self.take(Val::Place(*local, path, at), None, e.range);
                    t = Val::Fresh;
                } else {
                    self.read(&t, None);
                }
                let leaves = self.under(*local, &[]);
                let gave = leaves
                    .iter()
                    .any(|k| matches!(self.get(k), Some(State::Given(_) | State::Maybe(_))));
                let left = leaves.iter().any(|k| self.get(k) == Some(State::Held));
                self.scopes.pop();
                if let Some(f) = &mut self.flow {
                    f.retain(|(l, _), _| l != local);
                }
                self.flow = merge(before, self.flow.take());
                if gave {
                    self.take(v, None, e.range);
                    if left {
                        self.only_read(value.range, Some(then));
                    }
                } else {
                    self.read(&v, Some(then));
                }
                match t {
                    Val::Look(_) => t,
                    _ => fresh(e.ty),
                }
            }
            ExprKind::Binary(op, a, b) => {
                let v = self.value(a);
                self.read(&v, None);
                // The right side of `&&` and `||` runs only when the left doesn't
                // settle it.
                let settled = matches!(op, BinOp::And | BinOp::Or).then(|| self.flow.clone());
                let v = self.value(b);
                self.read(&v, None);
                if let Some(settled) = settled {
                    self.flow = merge(settled, self.flow.take());
                }
                Val::Plain
            }
            // An item of a list of unique values is a look: `remove(at:)` takes it
            // out [B7].
            ExprKind::ListAt { list, index }
            | ExprKind::ListItem { list, index }
            | ExprKind::ListDraw { list, index } => {
                for x in [list, index] {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                if !list.ty.is_unique() {
                    return Val::Plain;
                }
                let (m, k) = (self.render(list), self.render(index));
                match &e.kind {
                    ExprKind::ListAt { .. } => {
                        self.list_look(list, format!("{m}[{k}]"), k, Some(e.range), e.range)
                    }
                    ExprKind::ListDraw { .. } => self.list_look(
                        list,
                        format!("random(from: {m})"),
                        "i".into(),
                        None,
                        e.range,
                    ),
                    _ => self.list_look(list, format!("{m}[{k}]"), k, None, e.range),
                }
            }
            // A map value holds nothing unique: what it is asked reads [lang-core-2].
            ExprKind::MapAt { home, key, or, .. } => {
                if let crate::thir::MapHome::Value(m) = home {
                    let v = self.value(m);
                    self.read(&v, None);
                }
                for x in [Some(key), or.as_ref()].into_iter().flatten() {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                Val::Plain
            }
            ExprKind::MapPut { key, value, .. } => {
                for x in [key, value] {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                Val::Plain
            }
            ExprKind::MapAllOf { map, .. } => {
                let v = self.value(map);
                self.read(&v, None);
                Val::Plain
            }
            ExprKind::EmptyMap => Val::Plain,
            // `xs[i] = v`. A list of unique values takes `v`, and the item there
            // would vanish [B7]; another list reads what it is given.
            ExprKind::ListSet {
                list, index, value, ..
            } => {
                for x in [list, index] {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                let v = self.value(value);
                if value.ty.is_unique() {
                    let (m, k) = (self.render(list), self.render(index));
                    self.take(v, Some(format!("`{m}`")), value.range);
                    let what = words(&value.ty.name(&self.cx));
                    self.say(
                        2,
                        e.range,
                        Diagnostic::error(
                            "P0706",
                            e.range,
                            format!("the {what} at `{m}[{k}]` would vanish here: putting another in its place loses it."),
                        )
                        .help(format!(
                            "Take it out first with `{m}.remove(at: {k})` and hand it on, or add the new one with `{m}.add(…)`."
                        )),
                    );
                } else {
                    self.read(&v, None);
                }
                Val::Plain
            }
            // `insert(v, at: i)`, `remove(at: i)`, `add(v)`: a list of unique values
            // takes `v`, and gives the item taken out, held [B7].
            ExprKind::ListEdit {
                edit,
                place,
                index,
                value,
            } => {
                if let Some(x) = index {
                    let v = self.value(x);
                    self.read(&v, None);
                }
                let name = match place {
                    Place::Local(id) => {
                        self.read(&Val::Place(*id, Vec::new(), e.range), None);
                        Some(format!("`{}`", self.local(*id).name))
                    }
                    Place::Var(i) => Some(format!("`{}`", self.b.unit.vars[*i].name)),
                    Place::Host(_) => None,
                };
                if let Some(x) = value {
                    let v = self.value(x);
                    if x.ty.is_unique() {
                        self.take(v, name, x.range);
                    } else {
                        self.read(&v, None);
                    }
                }
                match edit {
                    ListEdit::RemoveAt => fresh(e.ty),
                    ListEdit::Insert | ListEdit::Push => Val::Plain,
                }
            }
            ExprKind::Unary(_, x)
            | ExprKind::BodyOf(x)
            | ExprKind::PlacedEntity(x)
            | ExprKind::RemoteRead { entity: x, .. }
            | ExprKind::EnumName(x)
            | ExprKind::TraitName(x)
            | ExprKind::TraitNames(x)
            | ExprKind::ToInt(_, x)
            | ExprKind::ToFloat(x)
            | ExprKind::VecOp(_, x)
            | ExprKind::ThingEntity(x)
            | ExprKind::ThingHandle(x)
            | ExprKind::ThingOn(x, _)
            | ExprKind::OwnThing { entity: x, .. }
            | ExprKind::UnitOn(x, _)
            | ExprKind::Count(x)
            | ExprKind::ToTrait { value: x, .. }
            | ExprKind::CaseIs { value: x, .. }
            | ExprKind::CaseField { value: x, .. }
            | ExprKind::Has { value: x, .. }
            | ExprKind::RandomIn(x) => {
                let v = self.value(x);
                self.read(&v, Some(e));
                Val::Plain
            }
            // A host's node reads its values, and gives a plain one.
            ExprKind::Host(h) => {
                for x in &h.args {
                    let v = self.value(x);
                    self.read(&v, Some(e));
                }
                Val::Plain
            }
            ExprKind::Maths(_, xs) => {
                for x in xs {
                    let v = self.value(x);
                    self.read(&v, Some(e));
                }
                Val::Plain
            }
            ExprKind::VecWith(_, a, b) | ExprKind::ScriptCall { name: a, arg: b } => {
                for x in [a, b] {
                    let v = self.value(x);
                    self.read(&v, Some(e));
                }
                Val::Plain
            }
            ExprKind::RangeOf { from, to, step, .. } => {
                for x in [Some(from), Some(to), step.as_ref()].into_iter().flatten() {
                    let v = self.value(x);
                    self.read(&v, Some(e));
                }
                Val::Plain
            }
            ExprKind::InRange { value, range } => {
                for x in [value, range] {
                    let v = self.value(x);
                    self.read(&v, Some(e));
                }
                Val::Plain
            }
            ExprKind::CaseValue { args, .. } | ExprKind::ListOf(args) => {
                for a in args {
                    let v = self.value(a);
                    self.consume(v, a.ty, a.range);
                }
                fresh(e.ty)
            }
            ExprKind::Interp(parts) => {
                for p in parts {
                    if let InterpPart::Value(x) = p {
                        let v = self.value(x);
                        self.read(&v, None);
                    }
                }
                Val::Plain
            }
            // `ticket.destroy()`: the value spent, handed to nothing [lang-core-4].
            ExprKind::Destroy(x) => {
                let v = self.value(x);
                self.consume(v, x.ty, x.range);
                Val::Plain
            }
            // A map written out: its keys read, its values (nothing unique) put in.
            ExprKind::MapOf(entries) => {
                for (k, x) in entries {
                    let v = self.value(k);
                    self.read(&v, None);
                    let v = self.value(x);
                    self.consume(v, x.ty, x.range);
                }
                Val::Plain
            }
            ExprKind::Query { region, .. } => {
                if let Some((a, b)) = region {
                    for x in [a, b] {
                        let v = self.value(x);
                        self.read(&v, None);
                    }
                }
                Val::Plain
            }
            ExprKind::Var(i) if matches!(e.ty, Ty::Conserved(_)) => {
                self.whole_conserved(*i, e.range);
                Val::Plain
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::ModLoaded(_)
            | ExprKind::Str(_)
            | ExprKind::Asset(_)
            | ExprKind::EnumCase(..)
            | ExprKind::Var(_)
            | ExprKind::Setting(_)
            | ExprKind::SelfEntity
            | ExprKind::DataAll { .. }
            | ExprKind::DataRevision { .. }
            | ExprKind::EmptyList
            | ExprKind::Need(_)
            | ExprKind::NeedVar { .. }
            | ExprKind::NeedSetting { .. }
            | ExprKind::OldField(_)
            | ExprKind::Error => Val::Plain,
        }
    }

    /// A look at an item of `list`, a list of unique values [B7]: read as `read`
    /// (`drops[0]`), taken out with `remove(at: key)`, at `at`; `index` is the read
    /// a fix replaces.
    fn list_look(
        &self,
        list: &Expr,
        read: String,
        key: String,
        index: Option<TextRange>,
        at: TextRange,
    ) -> Val {
        let item = list.ty.item().unwrap_or(Ty::Error);
        Val::Look(Rc::new(Source {
            map: self.render(list),
            key,
            value: words(&item.name(&self.cx)),
            name: Some(at),
            index,
            of_fn: None,
            list: Some(read),
        }))
    }

    /// A match takes value `v`, of enum type `ty`, apart as its case `case`: `v` is
    /// given, and each unique value in the case is the arm's to hand on, by the name
    /// `binds` gives it. One with no name would vanish.
    fn apart(&mut self, v: &Val, ty: Ty, case: u16, binds: &[Option<LocalId>], at: TextRange) {
        if matches!(v, Val::Look(_)) {
            return;
        }
        let Ty::Payload(p) = ty else { return };
        let (name, fields) = &p.cases[usize::from(case)];
        for (i, (field, t)) in fields.iter().enumerate() {
            if t.is_unique() && binds.get(i).copied().flatten().is_none() {
                self.say(
                    2,
                    at,
                    Diagnostic::error(
                        "P0706",
                        at,
                        format!("the `{field}` of `.{name}` would vanish here: its arm gives it no name."),
                    )
                    .help("name it in the arm, and hand it on"),
                );
            }
        }
        self.take(v.clone(), Some("the match's arm".into()), at);
    }

    /// A value of enum type `ty` made at `at` and matched at once: P0706 when an arm
    /// takes a case that holds something unique without taking it apart.
    fn unnamed(&mut self, at: TextRange, ty: Ty, arms: &[crate::thir::Arm]) {
        let Ty::Payload(p) = ty else { return };
        let holds = |c: &u16| holds_part(ty, *c);
        let mut named = BTreeSet::new();
        let mut lost = false;
        for a in arms {
            match a.pat {
                Pat::CaseOf { case, .. } if a.guard.is_none() => {
                    named.insert(case);
                }
                Pat::Case(case) => {
                    lost |= holds(&case);
                    named.insert(case);
                }
                Pat::Else | Pat::Bind(_) => {
                    lost |= (0..p.cases.len() as u16).any(|c| holds(&c) && !named.contains(&c));
                }
                _ => {}
            }
        }
        if lost {
            self.only_read(at, None);
        }
    }

    /// What a closure or a `where` handed over, which it may not (P0725), counted as
    /// handed over.
    fn closure_gave(&mut self) {
        for (id, path, at) in std::mem::take(&mut self.closure_took) {
            for k in self.under(id, &path) {
                if let Some(State::Held) = self.get(&k) {
                    self.set(k, State::Given(Gift { at, to: None }));
                }
            }
        }
    }

    /// An arm's `where`: it reads what it tests, and hands nothing over, since the
    /// arms after it are tried with everything still there.
    fn guard(&mut self, test: &Expr) {
        self.closure += 1;
        let before = std::mem::replace(&mut self.guard, true);
        let v = self.value(test);
        self.read(&v, None);
        self.guard = before;
        self.closure -= 1;
        self.closure_gave();
    }

    /// A call's arguments: a unique one is taken (a mod's function takes what it is
    /// given, Q7), any other read.
    fn args(&mut self, args: &[Expr], whom: Option<String>) {
        for a in args {
            let v = self.value(a);
            if a.ty.is_unique() {
                self.take(v, whom.clone(), a.range);
            } else {
                self.read(&v, None);
            }
        }
    }
}
