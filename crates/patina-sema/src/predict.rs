//! Predicted code (decisions, "Input and prediction": P2, P3): what a `predicted on`
//! handler may do outside `server { }`, checked over typed bodies, and where its
//! code makes the effects the engine predicts and compares.
//!
//! A handler is checked directly; a function it calls is checked through a summary of
//! its body (what it does that the player's machine can't, and the effects it makes),
//! worked out for every function of the mod and closed over the calls between them,
//! as which functions wait is ([`crate::items::mark_waits`]). So a call to a needed
//! component's `start_for` is safe because `start_for` only starts a reaction
//! cooldown, and a call to a function that reads a plain var is an error at the call,
//! naming the line in the function.
//!
//! The rules, outside `server { }`:
//!
//! - reading a plain `var` (only the server has it) is an error;
//! - changing a plain `var` is an error, and so is changing a synced var inside
//!   `server { }` (the player's machine skips the block, so the two would disagree);
//! - a host binding whose `predicted` class is `server` is an error, with a fix that
//!   wraps the line in `server { }`; `route` and `read` are allowed;
//! - a call on another entity, `emit`, `start`, amounts and `wait` are errors;
//! - a local declared outside `server { }` may not be set inside it;
//! - `aim` is read only in a predicted handler.

use std::collections::BTreeMap;

use patina_syntax::{LineIndex, TextRange};

use crate::diag::Diagnostic;
use crate::items::{Audience, ComponentSig};
use crate::prelude::{HostPrelude, Predicted};
use crate::thir::{Expr, ExprKind, InterpPart, LocalId, Place, Stmt, Trigger, TypedBody, WaitKind};

/// Which body of a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Handler(usize),
    Fn(usize),
    Other,
}

/// One effect a predicted handler's code can make, where its code makes it: the
/// engine compares both machines' effects, and names this place when they differ
/// (the `manifold.debug` section's effect records).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EffectSite {
    /// 0 a synced write, 1 a cooldown start, 2 a tag, 3 a motion start, 4 a motion
    /// stop, 5 a sound cue, 6 an effect cue.
    pub kind: u8,
    /// The component's full key, the cooldown's key, the cue's key.
    pub key: String,
    /// A synced write's field, by its index in the part.
    pub field: u32,
    pub file: String,
    pub range: TextRange,
}

/// A predicted handler's effects, for the debug section.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HandlerEffects {
    pub component: usize,
    pub handler: usize,
    /// `FrostStaff.on press(@game:cast)`: the name the engine's divergences carry.
    pub name: String,
    pub sites: Vec<EffectSite>,
}

/// What predicted code can't do that a function does: the first such thing, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unsafe {
    what: String,
    file: String,
    range: TextRange,
}

#[derive(Clone, Debug, Default)]
struct Summary {
    unsafe_: Option<Unsafe>,
    /// The first synced var its code changes, itself or through what it calls:
    /// fine in predicted code, a disagreement inside `server { }` (which only the
    /// server runs).
    synced: Option<Unsafe>,
    /// The effects its own code makes: kind, key, field.
    effects: Vec<(u8, String, u32)>,
    /// The functions of the mod it calls (outside `server { }`).
    calls: Vec<(usize, usize, Vec<Whose>, TextRange)>,
    /// The file its body is in.
    file: String,
    /// The parameters it asks the press's reaction for something on
    /// (`user.start_cooldown(…)`, or `start(…)` on the `self` of `extend Motions`):
    /// fine when what is passed there is the handler's own body.
    on_params: Vec<usize>,
}

/// `CoinPurse` to `coin_purse`, as part keys spell a component.
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The part a var lives in and its field there: `(patina-frost:frost_staff--public, 0)`.
pub fn var_field(mod_id: &str, c: &ComponentSig, var: usize) -> (String, u32) {
    let audience = c.vars[var].audience;
    let base = snake(&c.name);
    let key = match audience.part_suffix() {
        Some(s) => format!("{mod_id}:{base}--{s}"),
        None => format!("{mod_id}:{base}"),
    };
    let field = c.vars[..var]
        .iter()
        .filter(|v| v.audience == audience)
        .count() as u32;
    (key, field)
}

/// The cooldown key a mod's code names `key` by: the mod's own namespace, so two
/// mods' "recharge" never share a cooldown.
pub fn cooldown_key(mod_id: &str, key: &str) -> String {
    format!("{mod_id}:{key}")
}

struct Pass<'a> {
    components: &'a [ComponentSig],
    prelude: &'a HostPrelude,
    mod_id: &'a str,
}

/// Visit `f` on each direct child expression and statement list of `e`.
fn children<'e>(e: &'e Expr, ex: &mut dyn FnMut(&'e Expr), st: &mut dyn FnMut(&'e [Stmt])) {
    match &e.kind {
        ExprKind::Binary(_, a, b) => {
            ex(a);
            ex(b);
        }
        ExprKind::Unary(_, a)
        | ExprKind::BodyOf(a)
        | ExprKind::EnumName(a)
        | ExprKind::Try(a)
        | ExprKind::ToInt(_, a)
        | ExprKind::ToFloat(a)
        | ExprKind::Some(a) => ex(a),
        ExprKind::HostCall { receiver, args, .. } => {
            ex(receiver);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::Call { args, .. }
        | ExprKind::Start { args, .. }
        | ExprKind::AmountVar { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::CaseValue { args, .. } => args.iter().for_each(&mut *ex),
        ExprKind::Field { base: a, .. }
        | ExprKind::VecOp(_, a)
        | ExprKind::ToTrait { value: a, .. } => ex(a),
        ExprKind::RemoteCall { entity, args, .. } => {
            ex(entity);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::AmountHeld { target, args, .. } => {
            ex(target);
            args.iter().for_each(&mut *ex);
        }
        ExprKind::Mint { count, reason, .. } => {
            ex(count);
            ex(reason);
        }
        ExprKind::OptChain { value, then, .. } => {
            ex(value);
            ex(then);
        }
        ExprKind::Interp(parts) => {
            for p in parts {
                if let InterpPart::Value(v) = p {
                    ex(v);
                }
            }
        }
        ExprKind::OrElse { value, default } | ExprKind::OptOr { value, default } => {
            ex(value);
            ex(default);
        }
        ExprKind::OrExit { value, exit } | ExprKind::OptExit { value, exit } => {
            ex(value);
            st(std::slice::from_ref(exit));
        }
        ExprKind::Match { scrutinee, arms } => {
            ex(scrutinee);
            for a in arms {
                st(&a.stmts);
                if let Some(v) = &a.value {
                    ex(v);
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
            ex(cond);
            st(then);
            ex(then_value);
            st(otherwise);
            ex(else_value);
        }
        ExprKind::Wait(w) => match &w.kind {
            WaitKind::Time(x) | WaitKind::Until(x) => ex(x),
            WaitKind::First(arms) => {
                for a in arms {
                    match &a.trigger {
                        Trigger::Time(x) | Trigger::Until(x) | Trigger::Call(x) => ex(x),
                    }
                    st(&a.stmts);
                    if let Some(v) = &a.value {
                        ex(v);
                    }
                }
            }
        },
        _ => {}
    }
}

/// What one body does, as a predicted handler would see it, reported to `found`
/// with whether it stands inside `server { }` and the top statement it is in.
#[derive(Clone, Debug)]
enum Op {
    ReadPlain(usize),
    WritePlain(usize),
    WriteSynced(usize),
    Host {
        name: String,
        class: Predicted,
        target: Option<String>,
        key: Option<String>,
    },
    Remote(String),
    /// A host function the press's reaction answers (motion, cooldowns, tags,
    /// cues), called on something other than the handler's own body.
    HostOther(String),
    /// The same on what the function was given as parameter `0`.
    OnParam(usize),
    /// `if let x: Entity with C = …`: whether another entity has components.
    WithOther(String),
    Emit(String),
    Start,
    Amount,
    Wait,
    /// A call of the mod's function, and whose body each of its arguments is.
    Call(u16, usize, Vec<Whose>),
    Aim,
    /// A local declared outside `server { }`, set inside it.
    SetOuter(LocalId),
}

struct Walk<'w> {
    /// The parameters of the function being walked (none for a handler).
    params: &'w [LocalId],
    /// Inside an `if let x: Entity with C = …` already reported for asking what
    /// another entity has: what its block does to that entity is the same
    /// mistake, with the same fix, and is not reported again.
    under_with: bool,
    in_server: bool,
    /// The top statement being walked: what a fix wraps.
    stmt: TextRange,
    /// Locals declared inside the current `server { }` blocks.
    server_locals: Vec<LocalId>,
    found: &'w mut dyn FnMut(Op, TextRange, bool, TextRange),
}

impl Pass<'_> {
    fn walk_stmts(&self, w: &mut Walk<'_>, list: &[Stmt], top: bool) {
        for s in list {
            if top {
                w.stmt = s.range();
            }
            self.walk_stmt(w, s);
        }
    }

    fn walk_stmt(&self, w: &mut Walk<'_>, s: &Stmt) {
        match s {
            Stmt::Let { local, init, .. } => {
                self.walk_expr(w, init);
                if w.in_server {
                    w.server_locals.push(*local);
                }
            }
            Stmt::Assign {
                place,
                value,
                range,
                ..
            } => {
                self.walk_expr(w, value);
                match place {
                    Place::Var(i) => {
                        // A write of a synced var reads nothing of the server's.
                        let op = match self.var_audience(w, *i) {
                            Audience::Server => Op::WritePlain(*i),
                            _ => Op::WriteSynced(*i),
                        };
                        // The var's name, which starts the statement.
                        let name = CURRENT.with(|c| self.components[c.get()].vars[*i].name.len());
                        let at = TextRange::new(range.start, range.start + name as u32);
                        (w.found)(op, at, w.in_server, w.stmt);
                    }
                    Place::Local(id) => {
                        if w.in_server && !w.server_locals.contains(id) {
                            (w.found)(Op::SetOuter(*id), *range, true, w.stmt);
                        }
                    }
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                self.walk_expr(w, cond);
                self.walk_stmts(w, then, false);
                self.walk_stmts(w, otherwise, false);
            }
            Stmt::IfLet {
                local,
                value,
                with,
                then,
                otherwise,
                ..
            } => {
                let asks = !with.is_empty() && !w.in_server;
                if !with.is_empty() {
                    (w.found)(
                        Op::WithOther(with.join(", ")),
                        value.range,
                        w.in_server,
                        w.stmt,
                    );
                }
                self.walk_expr(w, value);
                if w.in_server {
                    w.server_locals.push(*local);
                }
                let before = w.under_with;
                w.under_with = before || asks;
                self.walk_stmts(w, then, false);
                w.under_with = before;
                self.walk_stmts(w, otherwise, false);
            }
            Stmt::Expr(e) => self.walk_expr(w, e),
            Stmt::Emit { name, range, .. } => {
                (w.found)(Op::Emit(name.clone()), *range, w.in_server, w.stmt)
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.walk_expr(w, v);
                }
            }
            Stmt::Fail { .. } => {}
            Stmt::While { cond, body, .. } => {
                self.walk_expr(w, cond);
                self.walk_stmts(w, body, false);
            }
            Stmt::For {
                local, items, body, ..
            } => {
                items.iter().for_each(|x| self.walk_expr(w, x));
                if w.in_server {
                    w.server_locals.push(*local);
                }
                self.walk_stmts(w, body, false);
            }
            Stmt::Defer { body, .. } => self.walk_stmts(w, body, false),
            Stmt::Server { body, .. } => {
                let before = std::mem::replace(&mut w.in_server, true);
                self.walk_stmts(w, body, false);
                w.in_server = before;
            }
        }
    }

    /// The audience of var `i` of the component being walked.
    fn var_audience(&self, _w: &Walk<'_>, i: usize) -> Audience {
        CURRENT.with(|c| {
            let ci = c.get();
            self.components[ci].vars[i].audience
        })
    }

    fn walk_expr(&self, w: &mut Walk<'_>, e: &Expr) {
        // What this expression itself does is found in a function of its own, so a
        // level of nesting costs this walk only its two lists (call K).
        self.found_in(w, e);
        let mut exprs: Vec<&Expr> = Vec::new();
        let mut lists: Vec<&[Stmt]> = Vec::new();
        children(e, &mut |x| exprs.push(x), &mut |l| lists.push(l));
        for x in exprs {
            self.walk_expr(w, x);
        }
        for l in lists {
            self.walk_stmts(w, l, false);
        }
    }

    /// Report what `e` itself does (not what is inside it) to the walk.
    fn found_in(&self, w: &mut Walk<'_>, e: &Expr) {
        let at = e.range;
        match &e.kind {
            ExprKind::Var(i) => {
                if self.var_audience(w, *i) == Audience::Server {
                    (w.found)(Op::ReadPlain(*i), at, w.in_server, w.stmt);
                }
            }
            ExprKind::HostCall {
                binding,
                receiver,
                args,
                ..
            } => {
                if let Some(m) = self.prelude.binding(*binding) {
                    // The reaction is the presser's: its motions, cooldowns and tags
                    // are predicted on the handler's own body and on no other.
                    if m.predicted == Predicted::Route {
                        match whose(receiver, w.params) {
                            Whose::Own => {}
                            Whose::Param(i) => (w.found)(Op::OnParam(i), at, w.in_server, w.stmt),
                            Whose::Other => {
                                if !w.under_with {
                                    (w.found)(
                                        Op::HostOther(m.name.clone()),
                                        at,
                                        w.in_server,
                                        w.stmt,
                                    );
                                }
                                return;
                            }
                        }
                    }
                    let key = args.first().and_then(|a| match &a.kind {
                        ExprKind::Str(s) | ExprKind::Asset(s) => Some(s.clone()),
                        // A motion's kind is its struct's name in the mod's.
                        ExprKind::ToTrait { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                    if m.target.as_deref() == Some("guest:aim") {
                        (w.found)(Op::Aim, at, w.in_server, w.stmt);
                    }
                    (w.found)(
                        Op::Host {
                            name: m.name.clone(),
                            class: m.predicted,
                            target: m.target.clone(),
                            key,
                        },
                        at,
                        w.in_server,
                        w.stmt,
                    );
                }
            }
            ExprKind::RemoteCall {
                component, func, ..
            } if !w.under_with => {
                let c = &self.components[*component as usize];
                (w.found)(
                    Op::Remote(format!("{}.{}", c.name, c.fns[*func].name)),
                    at,
                    w.in_server,
                    w.stmt,
                );
            }
            ExprKind::Start { .. } => (w.found)(Op::Start, at, w.in_server, w.stmt),
            ExprKind::Mint { .. } | ExprKind::AmountVar { .. } | ExprKind::AmountHeld { .. } => {
                (w.found)(Op::Amount, at, w.in_server, w.stmt)
            }
            ExprKind::Wait(_) => (w.found)(Op::Wait, at, w.in_server, w.stmt),
            ExprKind::Call {
                component,
                func,
                args,
                ..
            } => {
                let passes = args.iter().map(|a| whose(a, w.params)).collect();
                (w.found)(Op::Call(*component, *func, passes), at, w.in_server, w.stmt)
            }
            _ => {}
        }
    }

    /// The effect a host call makes when predicted, if it makes one.
    fn host_effect(&self, target: Option<&str>, key: Option<&str>) -> Option<(u8, String, u32)> {
        match target? {
            "Reaction.start_cooldown_of" => Some((1, cooldown_key(self.mod_id, key?), 0)),
            "Client.play_sound" => Some((5, key?.to_string(), 0)),
            "Entity.start_motion" => Some((3, format!("{}:{}", self.mod_id, key?), 0)),
            "Entity.stop_motion" => Some((4, String::new(), 0)),
            "Client.play_fx" => Some((6, key?.to_string(), 0)),
            _ => None,
        }
    }
}

/// Whose body a value a host function is called on is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    /// The handler's own (`entity`), or something of it (`entity.motion`,
    /// `entity.aim`), or no entity at all (`world`).
    Own,
    /// What the function was given as its parameter of this index (a struct's or
    /// an extended type's `self` is the first): whatever its caller passed.
    Param(usize),
    /// Anything else: it may be another entity.
    Other,
}

fn whose(receiver: &Expr, params: &[LocalId]) -> Whose {
    match &receiver.kind {
        ExprKind::SelfEntity => Whose::Own,
        // A value the host names on its own has no receiver.
        ExprKind::Error => Whose::Own,
        ExprKind::Local(id) => match params.iter().position(|p| p == id) {
            Some(i) => Whose::Param(i),
            None => Whose::Other,
        },
        ExprKind::HostCall { receiver, .. } => whose(receiver, params),
        ExprKind::BodyOf(x) => whose(x, params),
        _ => Whose::Other,
    }
}

/// The parameters of body `b` a caller passes: a function's (a handler's values
/// are the event's, never the caller's).
fn passed<'b>(b: &'b BodyIn<'_>) -> &'b [LocalId] {
    match b.which {
        Which::Fn(_) => &b.body.params,
        _ => &[],
    }
}

thread_local! {
    /// The component whose body is being walked (its vars' audiences).
    static CURRENT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One body to check.
pub struct BodyIn<'a> {
    pub component: usize,
    pub which: Which,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// Check the mod's predicted handlers and find their effects (module docs).
pub fn check(
    components: &[ComponentSig],
    prelude: &HostPrelude,
    mod_id: &str,
    bodies: &[BodyIn<'_>],
    texts: &BTreeMap<String, String>,
) -> (Vec<Diagnostic>, Vec<HandlerEffects>) {
    let pass = Pass {
        components,
        prelude,
        mod_id,
    };
    let mut diags = Vec::new();
    // Every function's summary, then closed over the calls between them.
    let mut summaries: BTreeMap<(usize, usize), Summary> = BTreeMap::new();
    for b in bodies {
        let Which::Fn(fi) = b.which else { continue };
        CURRENT.with(|c| c.set(b.component));
        let mut s = Summary {
            file: b.file.to_string(),
            ..Summary::default()
        };
        let comp = &components[b.component];
        {
            let mut found = |op: Op, at: TextRange, in_server: bool, _stmt: TextRange| {
                if in_server {
                    return;
                }
                let what = match &op {
                    Op::ReadPlain(i) => {
                        Some(format!("reads `{}`, a plain var", comp.vars[*i].name))
                    }
                    Op::WritePlain(i) => {
                        Some(format!("changes `{}`, a plain var", comp.vars[*i].name))
                    }
                    Op::WriteSynced(i) => {
                        let (key, field) = var_field(mod_id, comp, *i);
                        s.effects.push((0, key, field));
                        if s.synced.is_none() {
                            s.synced = Some(Unsafe {
                                what: format!("changes `{}`, which is synced", comp.vars[*i].name),
                                file: b.file.to_string(),
                                range: at,
                            });
                        }
                        None
                    }
                    Op::Host {
                        name,
                        class,
                        target,
                        key,
                    } => {
                        if let Some(e) = pass.host_effect(target.as_deref(), key.as_deref()) {
                            s.effects.push(e);
                        }
                        (*class == Predicted::Server).then(|| format!("calls `{name}`"))
                    }
                    Op::Remote(f) => Some(format!("calls `{f}` on another entity")),
                    Op::HostOther(f) => Some(format!("calls `{f}` on another entity")),
                    Op::WithOther(c) => Some(format!("checks whether another entity has {c}")),
                    Op::Emit(e) => Some(format!("emits `{e}`")),
                    Op::Start => Some("starts a task".into()),
                    Op::Amount => Some("moves amounts".into()),
                    Op::Wait => Some("waits".into()),
                    Op::Call(c, f, passes) => {
                        s.calls.push((*c as usize, *f, passes.clone(), at));
                        None
                    }
                    Op::OnParam(i) => {
                        if !s.on_params.contains(i) {
                            s.on_params.push(*i);
                        }
                        None
                    }
                    Op::Aim | Op::SetOuter(_) => None,
                };
                if let Some(what) = what
                    && s.unsafe_.is_none()
                {
                    s.unsafe_ = Some(Unsafe {
                        what,
                        file: b.file.to_string(),
                        range: at,
                    });
                }
            };
            let mut w = Walk {
                params: passed(b),
                under_with: false,
                in_server: false,
                stmt: b.body.range,
                server_locals: Vec::new(),
                found: &mut found,
            };
            pass.walk_stmts(&mut w, &b.body.stmts, true);
        }
        summaries.insert((b.component, fi), s);
    }
    // Close over calls: a function is as unsafe as what it calls, and makes their
    // effects too.
    loop {
        let mut changed = false;
        let keys: Vec<(usize, usize)> = summaries.keys().copied().collect();
        for k in keys {
            let calls = summaries[&k].calls.clone();
            for (cc, cf, passes, call_at) in calls {
                let callee = (cc, cf);
                let Some(cs) = summaries.get(&callee).cloned() else {
                    continue;
                };
                let s = summaries.get_mut(&k).expect("a summary");
                if s.unsafe_.is_none()
                    && let Some(u) = &cs.unsafe_
                {
                    let name = &components[callee.0].fns[callee.1].name;
                    s.unsafe_ = Some(Unsafe {
                        what: format!("calls `{name}`, which {}", u.what),
                        file: u.file.clone(),
                        range: u.range,
                    });
                    changed = true;
                }
                if s.synced.is_none()
                    && let Some(u) = &cs.synced
                {
                    let name = &components[callee.0].fns[callee.1].name;
                    s.synced = Some(Unsafe {
                        what: format!("calls `{name}`, which {}", u.what),
                        file: u.file.clone(),
                        range: u.range,
                    });
                    changed = true;
                }
                // What the callee asks of a parameter, it asks of what this function
                // passes there: its own parameter, the handler's body, or another
                // entity.
                for &i in &cs.on_params {
                    match passes.get(i).copied().unwrap_or(Whose::Other) {
                        Whose::Own => {}
                        Whose::Param(j) => {
                            if !s.on_params.contains(&j) {
                                s.on_params.push(j);
                                changed = true;
                            }
                        }
                        Whose::Other => {
                            if s.unsafe_.is_none() {
                                let name = &components[callee.0].fns[callee.1].name;
                                s.unsafe_ = Some(Unsafe {
                                    what: format!("calls `{name}` on another entity"),
                                    file: s.file.clone(),
                                    range: call_at,
                                });
                                changed = true;
                            }
                        }
                    }
                }
                for e in cs.effects {
                    if !s.effects.contains(&e) {
                        s.effects.push(e);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    let line_of = |file: &str, r: TextRange| -> u32 {
        texts
            .get(file)
            .map_or(0, |t| LineIndex::new(t).line_col(r.start).line)
    };
    // A host function's name within its call: `tell` in `world.tell("Hi")`.
    let name_in = |file: &str, at: TextRange, name: &str| -> TextRange {
        let Some(text) = texts.get(file) else {
            return at;
        };
        let Some(call) = text.get(at.start as usize..at.end as usize) else {
            return at;
        };
        let found = call
            .match_indices(name)
            .filter(|(i, _)| {
                let before = call[..*i].chars().last();
                let after = call[i + name.len()..].chars().next();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
            .map(|(i, _)| i)
            .last();
        match found {
            Some(i) => TextRange::new(at.start + i as u32, at.start + (i + name.len()) as u32),
            None => at,
        }
    };
    let wrap = |file: &str, stmt: TextRange| -> Option<String> {
        let text = texts.get(file)?;
        let s = text.get(stmt.start as usize..stmt.end as usize)?;
        Some(format!("server {{ {s} }}"))
    };

    let mut effects = Vec::new();
    for b in bodies {
        let comp = &components[b.component];
        CURRENT.with(|c| c.set(b.component));
        let predicted = match b.which {
            Which::Handler(hi) => comp.handlers[hi].predicted.is_some(),
            _ => false,
        };
        let mut sites: Vec<EffectSite> = Vec::new();
        let mut out: Vec<Diagnostic> = Vec::new();
        {
            let file = b.file;
            let mut found = |op: Op, at: TextRange, in_server: bool, stmt: TextRange| {
                if !predicted {
                    // Outside predicted handlers only the press's aim is refused.
                    if let (Op::Aim, Which::Handler(_)) = (&op, b.which) {
                        out.push(
                            Diagnostic::error(
                                "P0842",
                                at,
                                "`aim` is a press's aim: only a predicted handler has one",
                            )
                            .help("read it in `predicted on press`, where both machines cast the same ray"),
                        );
                    }
                    return;
                }
                let wrap_fix = |d: Diagnostic| match wrap(file, stmt) {
                    Some(text) => d.fix("Wrap in server { }", stmt, text),
                    None => d,
                };
                match op {
                    Op::ReadPlain(i) if !in_server => {
                        let v = &comp.vars[i];
                        out.push(
                            Diagnostic::error(
                                "P0832",
                                at,
                                format!(
                                    "`{}` is a plain `var`, which only the server has, so predicted code can't read it",
                                    v.name
                                ),
                            )
                            .label(v.name_range, "the var")
                            .help("Make it `sync var` so the player's machine has it too, or read it inside `server { }`."),
                        );
                    }
                    Op::WritePlain(i) if !in_server => {
                        let v = &comp.vars[i];
                        out.push(wrap_fix(
                            Diagnostic::error(
                                "P0833",
                                at,
                                format!(
                                    "predicted code can't change `{}`: it's a plain `var`, which only the server has",
                                    v.name
                                ),
                            )
                            .help("Change it inside `server { }`, which runs only on the server."),
                        ));
                    }
                    Op::WriteSynced(i) if in_server => {
                        let v = &comp.vars[i];
                        out.push(
                            Diagnostic::error(
                                "P0834",
                                at,
                                format!(
                                    "`{}` is synced, and the player's machine skips `server {{ }}`, so the two machines would disagree about it",
                                    v.name
                                ),
                            )
                            .help("Change it outside `server { }`, where both machines run the same code."),
                        );
                    }
                    Op::WriteSynced(i) => {
                        let (key, field) = var_field(mod_id, comp, i);
                        sites.push(EffectSite {
                            kind: 0,
                            key,
                            field,
                            file: file.to_string(),
                            range: at,
                        });
                    }
                    Op::Host {
                        name,
                        class,
                        target,
                        key,
                    } if !in_server => {
                        if let Some((kind, key, field)) =
                            pass.host_effect(target.as_deref(), key.as_deref())
                        {
                            sites.push(EffectSite {
                                kind,
                                key,
                                field,
                                file: file.to_string(),
                                range: at,
                            });
                        }
                        if class == Predicted::Server {
                            // Designed (examples/scripts/08-grapple/mistakes/q1): at
                            // the function's name.
                            out.push(wrap_fix(
                                Diagnostic::error(
                                    "P0835",
                                    name_in(file, at, &name),
                                    format!(
                                        "`{name}` only happens on the server, and this handler is `predicted`: it also runs on the player's machine."
                                    ),
                                )
                                .help("Wrap it in `server { }`, so the player's machine skips it and the server does it once."),
                            ));
                        }
                    }
                    Op::Remote(f) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0836",
                            at,
                            format!(
                                "`{f}` runs on another entity, which only the server may change, so in predicted code it goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine predicts only its own body."),
                    )),
                    Op::HostOther(f) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0845",
                            at,
                            format!(
                                "`{f}` is predicted only on the player's own body (`entity`), so on another entity it goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine predicts its own body; what happens to anyone else is the server's to say."),
                    )),
                    Op::WithOther(c) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0845",
                            at,
                            format!(
                                "whether another entity has {c} is known only on the server, so in predicted code this `if let` goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine has its own body's components; anyone else's are the server's to read."),
                    )),
                    Op::Emit(e) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0837",
                            at,
                            format!("`emit {e}` runs handlers on the server, so in predicted code it goes in `server {{ }}`"),
                        ),
                    )),
                    Op::Start if !in_server => out.push(wrap_fix(Diagnostic::error(
                        "P0837",
                        at,
                        "a task runs on the server, so in predicted code `start` goes in `server { }`",
                    ))),
                    Op::Amount if !in_server => out.push(wrap_fix(Diagnostic::error(
                        "P0837",
                        at,
                        "amounts move only on the server, so in predicted code this goes in `server { }`",
                    ))),
                    // A wait in a predicted handler is the checker's (P0838).
                    Op::Call(c, f, passes) if !in_server => {
                        let callee = &components[c as usize].fns[f];
                        let s = summaries.get(&(c as usize, f));
                        // A function that asks the reaction for something on one
                        // of its parameters asks it of what is passed there.
                        let on_other = s.is_some_and(|s| {
                            s.on_params
                                .iter()
                                .any(|i| passes.get(*i).is_none_or(|w| *w != Whose::Own))
                        });
                        if on_other {
                            out.push(wrap_fix(
                                Diagnostic::error(
                                    "P0845",
                                    at,
                                    format!(
                                        "`{}` is predicted only on the player's own body (`entity`), so on another entity it goes in `server {{ }}`",
                                        callee.name
                                    ),
                                )
                                .help("The player's machine predicts its own body; what happens to anyone else is the server's to say."),
                            ));
                        }
                        if let Some(u) = s.and_then(|s| s.unsafe_.as_ref()) {
                            let line = line_of(&u.file, u.range);
                            out.push(wrap_fix(
                                Diagnostic::error(
                                    "P0841",
                                    at,
                                    format!(
                                        "`{}` can't run in predicted code: it {} ({} line {line})",
                                        callee.name, u.what, u.file
                                    ),
                                )
                                .help("Call it inside `server { }`, or make it read and change only what the player's machine has."),
                            ));
                        }
                        // Its effects are made here, as far as a creator reads it.
                        for (kind, key, field) in s.map(|s| s.effects.clone()).unwrap_or_default() {
                            sites.push(EffectSite {
                                kind,
                                key,
                                field,
                                file: file.to_string(),
                                range: at,
                            });
                        }
                    }
                    // Inside `server { }`: a function that changes a synced var
                    // changes it on the server alone, as a write in the block
                    // itself would.
                    Op::Call(c, f, _) => {
                        let callee = &components[c as usize].fns[f];
                        if let Some(u) = summaries
                            .get(&(c as usize, f))
                            .and_then(|s| s.synced.as_ref())
                        {
                            let line = line_of(&u.file, u.range);
                            out.push(
                                Diagnostic::error(
                                    "P0834",
                                    at,
                                    format!(
                                        "`{}` {}, and the player's machine skips `server {{ }}`, so the two machines would disagree about it ({} line {line})",
                                        callee.name, u.what, u.file
                                    ),
                                )
                                .help("Call it outside `server { }`, where both machines run the same code."),
                            );
                        }
                    }
                    Op::SetOuter(id) => {
                        let name = b.body.local(id).name.clone();
                        out.push(
                            Diagnostic::error(
                                "P0843",
                                at,
                                format!(
                                    "`{name}` is set inside `server {{ }}`, which the player's machine skips, so after the block the two machines would disagree about it"
                                ),
                            )
                            .help("Declare it inside the block, or set it outside."),
                        );
                    }
                    _ => {}
                }
            };
            let mut w = Walk {
                params: passed(b),
                under_with: false,
                in_server: false,
                stmt: b.body.range,
                server_locals: Vec::new(),
                found: &mut found,
            };
            pass.walk_stmts(&mut w, &b.body.stmts, true);
        }
        diags.extend(out.into_iter().map(|d| d.in_file(b.file)));
        if let (true, Which::Handler(hi)) = (predicted, b.which) {
            effects.push(HandlerEffects {
                component: b.component,
                handler: hi,
                name: comp.handlers[hi].display_name(&comp.name),
                sites,
            });
        }
    }
    (diags, effects)
}
