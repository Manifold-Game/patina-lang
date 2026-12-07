//! What one body does, as a predicted handler would see it: the walk over its typed
//! code that reports each thing it does ([`Op`]) with where it stands.

use patina_syntax::TextRange;

use patina_sema::items::{Audience, UnitSig};
use patina_sema::prelude::{HostPrelude, Predicted};
use patina_sema::thir::{Expr, ExprKind, LocalId, Place, Stmt, children};

use super::{BodyIn, CURRENT, Which, cooldown_key};

/// The mod being checked: its units, the host, and the mod's id (effect keys are in
/// its namespace).
pub(super) struct Pass<'a> {
    pub(super) components: &'a [UnitSig],
    pub(super) prelude: &'a HostPrelude,
    pub(super) mod_id: &'a str,
}

/// What one body does, as a predicted handler would see it, reported to `found`
/// with whether it stands inside `server { }` and the top statement it is in.
#[derive(Clone, Debug)]
pub(super) enum Op {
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

/// One walk over a body: where it stands, and where each thing it does is reported.
pub(super) struct Walk<'w> {
    /// The parameters of the function being walked (none for a handler).
    pub(super) params: &'w [LocalId],
    /// Inside an `if let x: Entity with C = …` already reported for asking what
    /// another entity has: what its block does to that entity is the same
    /// mistake, with the same fix, and is not reported again.
    pub(super) under_with: bool,
    pub(super) in_server: bool,
    /// The top statement being walked: what a fix wraps.
    pub(super) stmt: TextRange,
    /// Locals declared inside the current `server { }` blocks.
    pub(super) server_locals: Vec<LocalId>,
    /// Locals that hold the entity a trace hit (`if let other = hit.entity`).
    pub(super) hit_locals: Vec<LocalId>,
    pub(super) found: &'w mut dyn FnMut(Op, TextRange, bool, TextRange),
}

impl Pass<'_> {
    pub(super) fn walk_stmts(&self, w: &mut Walk<'_>, list: &[Stmt], top: bool) {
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
            // ([`patina_sema::check`]'s `held_call`): the held start only runs on the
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
            // Manifold's one context block is `server { }`.
            Stmt::Context { body, .. } => {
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
    /// function (`held#…`, [`patina_sema::items::Held::name`]).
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
                let changes = *op == patina_sema::thir::MapOp::Remove;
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
                        Some(patina_sema::check::TAGS_ADD | patina_sema::check::TAGS_REMOVE)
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
                let first = if c.is_attached() {
                    args.first().map_or(Whose::Other, |a| whose(a, w.params))
                } else {
                    whose(entity, w.params)
                };
                let on = whose(entity, w.params);
                let ok = c.foreign.is_some()
                    && match f.predictable {
                        patina_sema::items::Predictable::No => false,
                        patina_sema::items::Predictable::Yes => on == Whose::Own,
                        patina_sema::items::Predictable::OnFirst => {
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
            // A draw in predicted code is the run's, seeded from the call's seed (the
            // world's prediction salt, the player, the input tick and the handler),
            // the same on both machines: nothing to refuse [P7].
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
    pub(super) fn host_effect(
        &self,
        target: Option<&str>,
        key: Option<&str>,
    ) -> Option<(u8, String, u32)> {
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
pub(super) enum Whose {
    /// The handler's own (`entity`), or something of it (`entity.motion`,
    /// `entity.aim`), or no entity at all (`world`).
    Own,
    /// What the function was given as its parameter of this index (a struct's or
    /// an extended type's `self` is the first): whatever its caller passed.
    Param(usize),
    /// Anything else: it may be another entity.
    Other,
}

pub(super) fn whose(receiver: &Expr, params: &[LocalId]) -> Whose {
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
pub(super) fn passed<'b>(b: &'b BodyIn<'_>) -> &'b [LocalId] {
    match b.which {
        Which::Fn(_) => &b.body.params,
        _ => &[],
    }
}
