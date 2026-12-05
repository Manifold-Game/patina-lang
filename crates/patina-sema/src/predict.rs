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
use crate::thir::{Expr, ExprKind, LocalId, Place, Stmt, TypedBody, children};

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
    /// The first call it makes through a trait, itself or through what it calls:
    /// the server's, so another mod's predicted code doesn't call it.
    through_trait: Option<Unsafe>,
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
    /// The first `aim` it reads, itself or through what it calls: only a predicted
    /// handler has one (P0842 at a call from any other body).
    aims: Option<Unsafe>,
}

/// `CoinPurse` to `coin_purse`, as part keys spell a component.
/// A dependency's component held under its mod's name (`beltworks.Conveyor`, X1)
/// is keyed by its own name.
pub fn snake(name: &str) -> String {
    let name = name.rsplit('.').next().unwrap_or(name);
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

/// An asset kind as a sentence names one: `loot_table` is "a loot table".
fn a_kind(kind: &str) -> String {
    let words = kind.replace('_', " ");
    let an = words.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {words}", if an { "an" } else { "a" })
}

/// The cooldown key the host keeps for the `key` a mod's code names: the mod's own
/// namespace, so two mods' "recharge" never share a cooldown. A key the code
/// already wrote in its mod's names is that key (`"game:recharge"` in mod `game`
/// is `"recharge"`).
///
/// This is the host's rule (the engine's `scoped_cooldown_key`), which the host
/// applies to every key it is handed; an effect record carries its result, the
/// string the host uses. Applying it twice changes nothing.
pub fn cooldown_key(mod_id: &str, key: &str) -> String {
    match key.strip_prefix(mod_id) {
        Some(rest) if rest.starts_with(':') => key.to_string(),
        _ => format!("{mod_id}:{key}"),
    }
}

struct Pass<'a> {
    components: &'a [ComponentSig],
    prelude: &'a HostPrelude,
    mod_id: &'a str,
}

/// What one body does, as a predicted handler would see it, reported to `found`
/// with whether it stands inside `server { }` and the top statement it is in.
#[derive(Clone, Debug)]
enum Op {
    ReadPlain(usize),
    /// A read of a setting that names an asset only the server can resolve: the
    /// setting's index and the asset's kind.
    ReadServerSetting(usize, String),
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
    /// `world.all(…)`: a question of the server's world.
    Query,
    /// `if mod x`: whether a dependency loaded, which the engine answers the server
    /// alone (`calls.is-loaded`, E2).
    ModLoaded(String),
    /// A call through a trait, by its name (`Freezable.freeze`).
    Trait(String),
    Amount,
    Wait,
    /// A call of the mod's function, and whose body each of its arguments is.
    Call(u16, usize, Vec<Whose>),
    /// `x.aim`, and whose body `x` is.
    Aim(Whose),
    /// A local declared outside `server { }`, set inside it.
    SetOuter(LocalId),
    /// The entity a trace hit, passed to a function or put into a value.
    PassesHit,
    /// `tags.add(@t)` or `tags.remove(@t)` (by its name): on the handler's own body,
    /// or not; the tag's engine key, when written out [P3; tags-and-cues].
    TagWrite {
        name: String,
        own: bool,
        key: Option<String>,
    },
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
    /// Locals that hold the entity a trace hit (`if let other = hit.entity`).
    hit_locals: Vec<LocalId>,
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
                if self.is_the_hit(w, init) {
                    w.hit_locals.push(*local);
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
                    // A block's code is never predicted: it has no player's machine.
                    Place::BlockProp(_) => {}
                    Place::Local(id) => {
                        if w.in_server && !w.server_locals.contains(id) {
                            (w.found)(Op::SetOuter(*id), *range, true, w.stmt);
                        }
                        if self.is_the_hit(w, value) && !w.hit_locals.contains(id) {
                            w.hit_locals.push(*id);
                        }
                    }
                }
            }
            // A call held until a just-spawned entity exists
            // ([`crate::check`]'s `held_call`): the held start only runs on the
            // server, for an entity spawned in this run, which predicted code never
            // has, so the call as written is what is predicted [patina-1.0.md 167].
            Stmt::If {
                then, otherwise, ..
            } if self.is_held(then) => {
                self.walk_stmts(w, otherwise, false);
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
                if self.is_the_hit(w, value) {
                    w.hit_locals.push(*local);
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
            Stmt::Fail { values, .. } => values.iter().for_each(|x| self.walk_expr(w, x)),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            // A map's entry put in: a write of its var [A5].
            Stmt::MapSet {
                var,
                key,
                value,
                range,
            } => {
                self.walk_expr(w, key);
                self.walk_expr(w, value);
                let op = match self.var_audience(w, *var) {
                    Audience::Server => Op::WritePlain(*var),
                    _ => Op::WriteSynced(*var),
                };
                (w.found)(op, *range, w.in_server, w.stmt);
            }
            Stmt::ForMap {
                var, body, range, ..
            } => {
                if self.var_audience(w, *var) == Audience::Server {
                    (w.found)(Op::ReadPlain(*var), *range, w.in_server, w.stmt);
                }
                self.walk_stmts(w, body, false);
            }
            Stmt::ForMapAt { map, body, .. } => {
                self.walk_expr(w, map);
                self.walk_stmts(w, body, false);
            }
            Stmt::While {
                cond, body, step, ..
            } => {
                self.walk_expr(w, cond);
                self.walk_stmts(w, body, false);
                self.walk_stmts(w, step, false);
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
            Stmt::ForIn {
                local, list, body, ..
            } => {
                self.walk_expr(w, list);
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

    /// Whether `then` is a held call's start: the one statement starting a held
    /// function (`held#…`, [`crate::items::Held::name`]).
    fn is_held(&self, then: &[Stmt]) -> bool {
        matches!(
            then,
            [Stmt::Expr(Expr { kind: ExprKind::Start { component, func, .. }, .. })]
                if self
                    .components
                    .get(*component as usize)
                    .and_then(|c| c.fns.get(*func))
                    .is_some_and(|f| f.name.starts_with("held#"))
        )
    }

    /// Whether `e` is the entity a trace hit: `hit.entity` itself, a local that
    /// holds it, or either seen through `??` and an optional.
    ///
    /// On the player's machine that entity's handle is the machine's own and its
    /// lasting id is 0, so outside `server { }` it may be tested for and nothing
    /// else: a value made from it would differ between the two machines.
    fn is_the_hit(&self, w: &Walk<'_>, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Local(id) => w.hit_locals.contains(id),
            ExprKind::HostCall { binding, .. } => self
                .prelude
                .binding(*binding)
                .is_some_and(|m| m.target.as_deref() == Some("guest:hit.entity")),
            ExprKind::Some(x)
            | ExprKind::BodyOf(x)
            | ExprKind::PlacedEntity(x)
            | ExprKind::Try(x) => self.is_the_hit(w, x),
            ExprKind::OptOr { value, default } => {
                self.is_the_hit(w, value) || self.is_the_hit(w, default)
            }
            ExprKind::OptExit { value, .. } => self.is_the_hit(w, value),
            _ => false,
        }
    }

    /// Report what `e` itself does (not what is inside it) to the walk.
    fn found_in(&self, w: &mut Walk<'_>, e: &Expr) {
        let at = e.range;
        // The hit's entity handed on: an argument of a call, a field of a struct,
        // a value of an enum's case. (A component var cannot hold an entity in this
        // compiler; when one can, assigning the hit to a synced var belongs here.)
        let handed: &[Expr] = match &e.kind {
            ExprKind::HostCall { args, .. }
            | ExprKind::Call { args, .. }
            | ExprKind::Start { args, .. }
            | ExprKind::RemoteCall { args, .. }
            | ExprKind::CaseValue { args, .. } => args,
            ExprKind::StructLit { fields, .. } => fields,
            _ => &[],
        };
        for x in handed {
            if self.is_the_hit(w, x) {
                (w.found)(Op::PassesHit, x.range, w.in_server, w.stmt);
            }
        }
        match &e.kind {
            ExprKind::Var(i) | ExprKind::MapAll { var: i, .. } => {
                if self.var_audience(w, *i) == Audience::Server {
                    (w.found)(Op::ReadPlain(*i), at, w.in_server, w.stmt);
                }
            }
            // A map's entry is read from its var; taking one out changes it [A5].
            ExprKind::MapKey { op, var, .. } => {
                let changes = *op == crate::thir::MapOp::Remove;
                let op = match (self.var_audience(w, *var), changes) {
                    (Audience::Server, false) => Some(Op::ReadPlain(*var)),
                    (Audience::Server, true) => Some(Op::WritePlain(*var)),
                    (_, true) => Some(Op::WriteSynced(*var)),
                    (_, false) => None,
                };
                if let Some(op) = op {
                    (w.found)(op, at, w.in_server, w.stmt);
                }
            }
            // A change to a list in a component var: a write of its var
            // [lang-core-2].
            ExprKind::ListEdit {
                place: Place::Var(i),
                ..
            } => {
                let op = match self.var_audience(w, *i) {
                    Audience::Server => Op::WritePlain(*i),
                    _ => Op::WriteSynced(*i),
                };
                (w.found)(op, at, w.in_server, w.stmt);
            }
            ExprKind::Setting(i) => {
                let ty = CURRENT.with(|c| self.components[c.get()].settings[*i].ty);
                if let Some(kind) = self.prelude.server_asset(ty) {
                    (w.found)(
                        Op::ReadServerSetting(*i, kind.to_string()),
                        at,
                        w.in_server,
                        w.stmt,
                    );
                }
            }
            ExprKind::HostCall {
                binding,
                receiver,
                args,
                ..
            } => {
                if let Some(m) = self.prelude.binding(*binding) {
                    // A tag is changed through the press's reaction, on the presser's
                    // body: never another's, even in `server { }` [P3; tags-and-cues].
                    if matches!(
                        m.target.as_deref(),
                        Some(crate::check::TAGS_ADD | crate::check::TAGS_REMOVE)
                    ) {
                        let own = match whose(receiver, w.params) {
                            Whose::Own => true,
                            Whose::Param(i) => {
                                (w.found)(Op::OnParam(i), at, w.in_server, w.stmt);
                                true
                            }
                            Whose::Other => false,
                        };
                        let key = args.first().and_then(|a| match &a.kind {
                            // Already the engine's key (`items::tag_engine_key`).
                            ExprKind::Asset(s) => Some(s.clone()),
                            _ => None,
                        });
                        (w.found)(
                            Op::TagWrite {
                                name: m.name.clone(),
                                own,
                                key,
                            },
                            at,
                            w.in_server,
                            w.stmt,
                        );
                        return;
                    }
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
                        // A motion's kind: its struct's name in the struct's mod's
                        // (`base-player:dash`), as the checker named it (K1c).
                        ExprKind::ToTrait { name, .. } => Some(name.clone()),
                        _ => None,
                    });
                    if m.target.as_deref() == Some("guest:aim") {
                        (w.found)(Op::Aim(whose(receiver, w.params)), at, w.in_server, w.stmt);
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
                entity,
                component,
                func,
                args,
                ..
            } if !w.under_with => {
                let c = &self.components[*component as usize];
                // A dependency's function its surface marks predictable, on this
                // body (and given it first where it asks that): both machines run it
                // [K3; base-lib-4].
                let f = &c.fns[*func];
                let first = if c.is_component() {
                    args.first().map_or(Whose::Other, |a| whose(a, w.params))
                } else {
                    whose(entity, w.params)
                };
                let on = whose(entity, w.params);
                let ok = c.foreign.is_some()
                    && match f.predictable {
                        crate::items::Predictable::No => false,
                        crate::items::Predictable::Yes => on == Whose::Own,
                        crate::items::Predictable::OnFirst => {
                            on == Whose::Own && first == Whose::Own
                        }
                    };
                if ok {
                    return;
                }
                (w.found)(
                    Op::Remote(format!("{}.{}", c.name, c.fns[*func].name)),
                    at,
                    w.in_server,
                    w.stmt,
                );
            }
            ExprKind::Start { .. } => (w.found)(Op::Start, at, w.in_server, w.stmt),
            // A component added: the server's to do [rung 13].
            ExprKind::AddComponent { .. } => (w.found)(
                Op::Host {
                    name: "add".into(),
                    class: Predicted::Server,
                    target: None,
                    key: None,
                },
                at,
                w.in_server,
                w.stmt,
            ),
            ExprKind::Query { .. } => (w.found)(Op::Query, at, w.in_server, w.stmt),
            // A `Script` another mod's data names runs in that mod, which offers it
            // to the server's calls only [Q1; the owner's decision, 2026-12-05].
            ExprKind::ScriptCall { .. } => (w.found)(
                Op::Host {
                    name: "a `Script` another mod's data names".into(),
                    class: Predicted::Server,
                    target: None,
                    key: None,
                },
                at,
                w.in_server,
                w.stmt,
            ),
            ExprKind::ModLoaded(id) => {
                (w.found)(Op::ModLoaded(id.clone()), at, w.in_server, w.stmt)
            }
            ExprKind::TraitCall { name, .. } => {
                (w.found)(Op::Trait(name.clone()), at, w.in_server, w.stmt)
            }
            ExprKind::Mint { .. } | ExprKind::AmountVar { .. } | ExprKind::AmountHeld { .. } => {
                (w.found)(Op::Amount, at, w.in_server, w.stmt)
            }
            ExprKind::Wait(_) => (w.found)(Op::Wait, at, w.in_server, w.stmt),
            // A draw from the world's seed is the server's [T4].
            ExprKind::Random { .. } => (w.found)(
                Op::Host {
                    name: "random".to_string(),
                    class: crate::prelude::Predicted::Server,
                    target: None,
                    key: None,
                },
                at,
                w.in_server,
                w.stmt,
            ),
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
            // The kind as the call names it: the struct's mod's (K1c).
            "Entity.start_motion" => Some((3, key?.to_string(), 0)),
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
        ExprKind::BodyOf(x) | ExprKind::PlacedEntity(x) => whose(x, params),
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

/// What [`check`] gives: its diagnostics, each predicted handler's effects, and
/// which of the mod's functions predicted code in another mod may call, by component
/// and function index [K3; base-lib-4].
pub type Checked = (
    Vec<Diagnostic>,
    Vec<HandlerEffects>,
    BTreeMap<(usize, usize), crate::items::Predictable>,
);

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
) -> Checked {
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
                    Op::ReadServerSetting(i, kind) => Some(format!(
                        "reads `{}`, which names {}, known only to the server",
                        comp.settings[*i].name,
                        a_kind(kind)
                    )),
                    Op::WritePlain(i) => {
                        Some(format!("changes `{}`, a plain var", comp.vars[*i].name))
                    }
                    Op::WriteSynced(i) => {
                        let (key, field) = var_field(prelude.key_ns(mod_id), comp, *i);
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
                    Op::Query => Some("asks `world.all`".into()),
                    Op::ModLoaded(id) => Some(format!("asks whether `{id}` loaded")),
                    Op::Trait(f) => {
                        let what = format!("calls `{f}` through a trait");
                        if s.through_trait.is_none() {
                            s.through_trait = Some(Unsafe {
                                what: what.clone(),
                                file: b.file.to_string(),
                                range: at,
                            });
                        }
                        Some(what)
                    }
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
                    Op::Aim(_) => {
                        if s.aims.is_none() {
                            s.aims = Some(Unsafe {
                                what: "reads `aim`".into(),
                                file: b.file.to_string(),
                                range: at,
                            });
                        }
                        None
                    }
                    Op::TagWrite {
                        name, own: false, ..
                    } => Some(format!("changes a tag on another entity (`{name}`)")),
                    Op::SetOuter(_) | Op::PassesHit | Op::TagWrite { .. } => None,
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
                hit_locals: Vec::new(),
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
                if s.aims.is_none()
                    && let Some(u) = &cs.aims
                {
                    let name = &components[callee.0].fns[callee.1].name;
                    s.aims = Some(Unsafe {
                        what: format!("calls `{name}`, which {}", u.what),
                        file: u.file.clone(),
                        range: u.range,
                    });
                    changed = true;
                }
                if s.through_trait.is_none()
                    && let Some(u) = &cs.through_trait
                {
                    let name = &components[callee.0].fns[callee.1].name;
                    s.through_trait = Some(Unsafe {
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

    // Which of the mod's functions predicted code in another mod may call: those
    // whose code, closed over what it calls, does only what both machines answer,
    // and asks the press's reaction for nothing, or only of its first parameter
    // (an `extend`'s `self`) [K3; base-lib-4].
    let predictable: BTreeMap<(usize, usize), crate::items::Predictable> = summaries
        .iter()
        .filter(|(k, s)| {
            let (c, f) = **k;
            s.unsafe_.is_none()
                && s.through_trait.is_none()
                && s.synced.is_none()
                && s.aims.is_none()
                && !components[c].fns[f].waits
        })
        .filter_map(|(k, s)| match s.on_params.as_slice() {
            [] => Some((*k, crate::items::Predictable::Yes)),
            [0] => Some((*k, crate::items::Predictable::OnFirst)),
            _ => None,
        })
        .collect();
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
                // The press's aim is the presser's own: it is read as `entity.aim`,
                // in any body. On anything else it would still trace from the
                // presser's eye.
                if let Op::Aim(Whose::Param(_) | Whose::Other) = op {
                    out.push(
                        Diagnostic::error(
                            "P0842",
                            at,
                            "`aim` is the presser's own: read it as `entity.aim`; on anything else it would still trace from the presser's eye",
                        )
                        .help("A predicted handler's `entity` is the body that pressed; pass a hit entity on with `hit.entity` instead."),
                    );
                    return;
                }
                if !predicted {
                    // Outside predicted handlers the press's aim is refused: read
                    // here, or by a function called here.
                    if matches!(b.which, Which::Handler(_) | Which::Other) {
                        match &op {
                            // A tag is changed only through a press's reaction
                            // [P3; tags-and-cues]. Client code's is P0854.
                            Op::TagWrite { name, .. } if comp.client.is_none() => out.push(
                                Diagnostic::error(
                                    "P0825",
                                    at,
                                    format!(
                                        "`{name}` changes a tag through a press's reaction: only predicted code changes one, on its own body"
                                    ),
                                )
                                .help("change it in `predicted on press`, on `entity`, where both machines change it alike; the engine has no other way to change a tag"),
                            ),
                            Op::Aim(_) => out.push(
                                Diagnostic::error(
                                    "P0842",
                                    at,
                                    "`aim` is a press's aim: only a predicted handler has one",
                                )
                                .help("read it in `predicted on press`, where both machines cast the same ray"),
                            ),
                            Op::Call(c, f, _) => {
                                if let Some(u) = summaries
                                    .get(&(*c as usize, *f))
                                    .and_then(|s| s.aims.as_ref())
                                {
                                    let callee = &components[*c as usize].fns[*f];
                                    let line = line_of(&u.file, u.range);
                                    out.push(
                                        Diagnostic::error(
                                            "P0842",
                                            at,
                                            format!(
                                                "`{}` {} ({} line {line}), a press's aim: only a predicted handler has one",
                                                callee.name, u.what, u.file
                                            ),
                                        )
                                        .help("call it from `predicted on press`, where both machines cast the same ray"),
                                    );
                                }
                            }
                            _ => {}
                        }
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
                    // A tag changes through the press's reaction: on the presser's
                    // own body, where both machines change it [P3; tags-and-cues].
                    Op::TagWrite {
                        name, own: false, ..
                    } => out.push(
                        Diagnostic::error(
                            "P0825",
                            at,
                            format!(
                                "`{name}` changes a tag only on the player's own body (`entity`): the engine changes a tag through the press's reaction, even in `server {{ }}`"
                            ),
                        )
                        .help("change the presser's own tags here; another entity's tags can't be changed by a script"),
                    ),
                    Op::TagWrite { name, .. } if in_server => out.push(
                        Diagnostic::error(
                            "P0826",
                            at,
                            format!(
                                "`{name}` in `server {{ }}` would change the tag on the server only, and the player's machine skips the block, so the two machines would disagree"
                            ),
                        )
                        .help("Change it outside `server { }`, where both machines run the same code."),
                    ),
                    Op::TagWrite { key: Some(key), .. } => sites.push(EffectSite {
                        kind: 2,
                        key,
                        field: 0,
                        file: file.to_string(),
                        range: at,
                    }),
                    Op::TagWrite { .. } => {}
                    Op::PassesHit if !in_server => {
                        out.push(
                            Diagnostic::error(
                                "P0847",
                                at,
                                "the entity the aim hit is a different number on each machine, so predicted code can only test for it here",
                            )
                            .help("Use it inside `server { }`, where it is the server's own."),
                        );
                    }
                    Op::ReadServerSetting(i, kind) if !in_server => {
                        let s = &comp.settings[i];
                        out.push(
                            Diagnostic::error(
                                "P0846",
                                at,
                                format!(
                                    "`{}` names {}, which only the server knows, so predicted code can't read it here",
                                    s.name,
                                    a_kind(&kind)
                                ),
                            )
                            .label(s.name_range, "the setting")
                            .help("Read it inside `server { }`."),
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
                    // An item's synced var is its stack's state: predicted code changes
                    // the presser's own on both machines, the reaction's write
                    // [items-1, R12.4]. The journals name it in words, so no site.
                    Op::WriteSynced(_) if comp.is_item() => {}
                    Op::WriteSynced(i) => {
                        let (key, field) = var_field(prelude.key_ns(mod_id), comp, i);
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
                    // The player's machine has what it can see, not the world.
                    Op::Query if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0848",
                            at,
                            "`world.all` asks the server's world, so in predicted code it goes in `server { }`",
                        )
                        .help("The player's machine has only what it can see."),
                    )),
                    // Whether a mod loaded is the engine's answer to the server
                    // (`calls.is-loaded`, E2): the player's machine isn't asked.
                    Op::ModLoaded(id) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0835",
                            at,
                            format!(
                                "`if mod` asks the engine whether `{id}` loaded, which only the server answers, so in predicted code it goes in `server {{ }}`"
                            ),
                        )
                        .help("Wrap it in `server { }`, so the player's machine skips it and the server runs it once."),
                    )),
                    // A thing may be another mod's, and the engine gives a predicted
                    // run only the presser's own components: outside `server { }`
                    // it is the server's to call. Inside, code has a server
                    // handler's powers [P3; the owner's decision, 2026-12-04].
                    Op::Trait(f) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0849",
                            at,
                            format!(
                                "`{f}` is called through a trait, and the thing may be another mod's, which only the server has: in predicted code it goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine predicts only its own body's components; inside `server { }` the call is the server's."),
                    )),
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
                        // A call through a trait is the server's here, as in a
                        // server handler [the owner's decision, 2026-12-04].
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
                hit_locals: Vec::new(),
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
    (diags, effects, predictable)
}
