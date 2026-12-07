//! Client code (decisions, "Input and prediction": P6): what a `client component` may
//! do, checked over typed bodies and over the mod's components.
//!
//! A client component runs on every machine that can see its entity and only changes
//! how things look. Its code may read its settings, the synced vars of what it needs,
//! its entity, the frame's `dt`, and draw, play local sounds and compute; it may not
//! change game state or reach the server. The rules, each an error at its line:
//!
//! - a host binding the host does not answer on a player's machine (its `client`
//!   flag, from the host description's sides) is the server's: P0854;
//! - so are a call to a needed component's function, a function on another entity,
//!   `emit`, `start`, `wait`, amounts and adding a component: P0854;
//! - a struct's function, or one added to a type with `extend`, is called from
//!   client code when it only computes ([`computes`]): the same code then answers
//!   the server's check and the player's preview. One that does anything else is
//!   P0854 at the call, with the first thing it does that is not computing;
//! - a client component's `var` is each machine's own, so it can't be `sync`: P0857;
//! - a server component can't need a client component: P0858;
//! - outside client code, drawing and a model's drawn sockets are refused (P0860),
//!   and so are `me`, `camera` and `pointer` (P0859).
//!
//! Reading a need's var is checked where it is resolved (`check.rs`): a `sync` var and
//! a `sync(owner)` one are read (the owner's only on its owner's machine: anywhere
//! else the read ends that entity's run), a server-only var is P0856. A write to a
//! need's var is q3's P0850.

use crate::kinds::ManifoldKinds;
use patina_syntax::TextRange;

use std::collections::BTreeMap;

use patina_sema::diag::Diagnostic;
use patina_sema::items::{Holder, UnitSig};
use patina_sema::prelude::{HostPrelude, MemberKind};
use patina_sema::thir::{ExprKind, MapOp, Node, Place, Stmt, TypedBody};

/// One body of a component of the mod.
pub struct BodyIn<'a> {
    pub component: usize,
    /// The function it is the body of, by its index in its component's; none for
    /// a handler's or an upgrade's.
    pub func: Option<usize>,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

const LOOKS: &str = "Client code can only change how things look.";

fn refuse(range: TextRange, help: String) -> Diagnostic {
    Diagnostic::error("P0854", range, LOOKS).help(help)
}

/// The rules above, for the mod's own components and their bodies.
pub fn check(
    components: &[UnitSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let shared = computes(components, prelude, bodies);
    let is_client = |name: &str| {
        components
            .iter()
            .any(|c| c.name == name && c.client.is_some() && c.is_attached())
    };
    for c in components
        .iter()
        .filter(|c| c.is_attached() && c.foreign.is_none())
    {
        if c.client.is_some() {
            // A client component's vars are each machine's own: never synced.
            for v in c
                .vars
                .iter()
                .filter(|v| v.audience != patina_sema::items::Audience::Server)
            {
                out.push(
                    Diagnostic::error(
                        "P0857",
                        v.name_range,
                        format!(
                            "`{}` is this machine's own: client code's vars aren't synced",
                            v.name
                        ),
                    )
                    .help(format!(
                        "write `var {}`: each machine that sees the entity keeps its own; state \
                         every machine shares is a server component's `sync var`",
                        v.name
                    ))
                    .in_file(&c.file),
                );
            }
        } else {
            for n in c.needs.iter().filter(|n| is_client(&n.component)) {
                out.push(
                    Diagnostic::error(
                        "P0858",
                        n.component_range,
                        format!(
                            "`{}` is client code: a server component can't need it",
                            n.component
                        ),
                    )
                    .help(format!(
                        "client code runs on players' machines only; have `{}` need `{}` instead",
                        n.component, c.name
                    ))
                    .in_file(&c.file),
                );
            }
        }
    }
    for b in bodies {
        let Some(comp) = components.get(b.component) else {
            continue;
        };
        // A gizmo draws in the editor: its rules are editor code's [E5].
        if comp.is_gizmo() {
            continue;
        }
        if comp.client.is_none() {
            // Drawing, a model's drawn sockets and `me` are client code's.
            patina_sema::thir::walk(&b.body.stmts, &mut |node| {
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target.as_deref() == Some("guest:me")
                {
                    out.push(
                        Diagnostic::error(
                            "P0859",
                            e.range,
                            "`me`, the player at this machine, is client code's",
                        )
                        .help("server code is handed the player it is about (`by: Player`)")
                        .in_file(b.file),
                    );
                    return false;
                }
                // So is the camera [P6; reach-1].
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target
                        .as_deref()
                        .is_some_and(|t| t == "guest:camera" || t.starts_with("guest:camera."))
                {
                    out.push(
                        Diagnostic::error(
                            "P0859",
                            e.range,
                            "`camera`, this machine's view, is client code's",
                        )
                        .help("the server has no camera: a player's view is `entity.aim`")
                        .in_file(b.file),
                    );
                    return false;
                }
                // And the crosshair [reach].
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target.as_deref().is_some_and(|t| {
                        t == "guest:crosshair" || t.starts_with("guest:crosshair.")
                    })
                {
                    out.push(
                        Diagnostic::error(
                            "P0859",
                            e.range,
                            "`crosshair`, what this machine's player aims at, is client code's",
                        )
                        .help(
                            "the server has no crosshair: a body's aim is `entity.aim`, and \
                             client code sends what it targets with a request",
                        )
                        .in_file(b.file),
                    );
                    return false;
                }
                // And the pointer [P6; tier 1].
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target
                        .as_deref()
                        .is_some_and(|t| t == "guest:pointer" || t.starts_with("guest:pointer."))
                {
                    out.push(
                        Diagnostic::error(
                            "P0859",
                            e.range,
                            "`pointer`, this machine's pointer, is client code's",
                        )
                        .help(
                            "the server has no pointer: client code sends it what the player \
                             points at with a request",
                        )
                        .in_file(b.file),
                    );
                    return false;
                }
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target.as_deref().is_some_and(|t| {
                        t.starts_with("guest:draw")
                            || t == "guest:socket"
                            || t.starts_with("guest:client.")
                    })
                {
                    out.push(
                        Diagnostic::error(
                            "P0860",
                            e.range,
                            match m.target.as_deref() {
                                // A cue is the machine's that played it [tags-and-cues].
                                Some("guest:client.stop_cue") => format!(
                                    "`{}` is client code's: a cue is the machine's that played it",
                                    m.name
                                ),
                                // This machine's input [tier 1].
                                Some(t)
                                    if t.starts_with("guest:client.input.")
                                        || matches!(
                                            t,
                                            "guest:client.rumble"
                                                | "guest:client.would_use"
                                                | "guest:client.device"
                                                | "guest:client.gamepad"
                                        ) =>
                                {
                                    format!(
                                        "`{}` is client code's: it is the input of the player's own machine",
                                        m.name
                                    )
                                }
                                // A notice is on the player's own screen [TIER-2 A3].
                                Some("guest:client.notify") => format!(
                                    "`{}` is client code's: a notice is on the player's own screen; the server tells a player with `tell`",
                                    m.name
                                ),
                                Some(t) if t.starts_with("guest:client.") => format!(
                                    "`{}` is client code's: it plays on players' machines",
                                    m.name
                                ),
                                _ => format!(
                                    "`{}` is client code's: it draws on players' machines",
                                    m.name
                                ),
                            },
                        )
                        .help("put it in a `client component`'s `on frame`")
                        .in_file(b.file),
                    );
                    return false;
                }
                true
            });
            continue;
        }
        // A `sync` event's handler runs once, not each frame: what it would draw
        // lasts no frame [C9]. It sets a var `on frame` draws.
        if b.body.kind == patina_sema::thir::BodyKind::Handler && b.body.event != "frame" {
            patina_sema::thir::walk(&b.body.stmts, &mut |node| {
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target
                        .as_deref()
                        .is_some_and(|t| t.starts_with("guest:draw"))
                {
                    out.push(
                        Diagnostic::error(
                            "P0860",
                            e.range,
                            format!(
                                "`{}` draws in `on frame`: an event's handler runs once",
                                m.name
                            ),
                        )
                        .help("set a var here, and draw from it in `on frame`")
                        .in_file(b.file),
                    );
                    return false;
                }
                true
            });
        }
        patina_sema::thir::walk(&b.body.stmts, &mut |node| {
            let refused = match node {
                Node::Expr(e) => match &e.kind {
                    ExprKind::HostCall { binding, .. } => match prelude.binding(*binding) {
                        // An entity's tags are the server's, and a press's [P3;
                        // tags-and-cues].
                        Some(m)
                            if !m.client
                                && m.target
                                    .as_deref()
                                    .is_some_and(|t| t.starts_with("guest:tags.")) =>
                        {
                            Some((
                                e.range,
                                format!(
                                    "`{}` is the server's: client code has no entity's tags, to read \
                                     or change. A synced var the server sets can say what a tag would.",
                                    m.name
                                ),
                            ))
                        }
                        Some(m) if !m.client => Some((
                            e.range,
                            format!(
                                "`{}` is the server's: client code reads what this machine \
                                     has and draws. To ask the server for something, send a \
                                     `request` (A7).",
                                m.name
                            ),
                        )),
                        _ => None,
                    },
                    // A function of anything else: a struct's or an extended type's
                    // that only computes is the same on every machine, and client
                    // code calls it; no other.
                    ExprKind::Call {
                        component,
                        func,
                        qualified,
                        ..
                    } if usize::from(*component) != b.component => shared
                        .refusal(usize::from(*component), *func, qualified)
                        .map(|help| (e.range, help)),
                    ExprKind::RemoteCall { qualified, .. } => Some((
                        e.range,
                        format!("`{qualified}` runs on another entity, on the server."),
                    )),
                    ExprKind::Start { qualified, .. } => Some((
                        e.range,
                        format!("`start {qualified}` runs a task on the server."),
                    )),
                    ExprKind::Wait(_) => Some((
                        e.range,
                        "`on frame` runs once a frame and can't `wait`: keep time with `dt`."
                            .to_string(),
                    )),
                    ExprKind::Mint { .. }
                    | ExprKind::AmountVar { .. }
                    | ExprKind::AmountHeld { .. } => Some((
                        e.range,
                        "Amounts are the server's to make and move.".to_string(),
                    )),
                    ExprKind::AddComponent { .. } => {
                        Some((e.range, "Adding a component is the server's.".to_string()))
                    }
                    _ => None,
                },
                Node::Stmt(s) => match s {
                    Stmt::Emit { range, .. } => Some((
                        *range,
                        "An event is the server's to raise. To ask the server for something, \
                         send a `request` (A7)."
                            .to_string(),
                    )),
                    _ => None,
                },
            };
            match refused {
                Some((range, help)) => {
                    out.push(refuse(range, help).in_file(b.file));
                    false
                }
                None => true,
            }
        });
    }
    out
}

/// Something a function's code does, as [`computes`] sees it.
enum Does {
    /// What stops it only computing, as a clause after the function's name: "reads
    /// `price`, a component's var".
    Not(String),
    /// A call of a function of the mod: whatever that one does.
    Call(usize, usize),
}

/// Which of the mod's functions only compute, and of each that does not, the first
/// thing that says so.
///
/// A function only computes when its code reads nothing but its parameters (a
/// struct's or an extended type's `self` is the first) and what it makes from
/// them, gives back a value, and does nothing else: no component's var or setting,
/// no `entity`, no host member that reads the world or changes it (the few that
/// work a value out of a value are [`host_computes`]), no `random`, `print`,
/// `emit`, `start`, `wait`, amount or `server { }`; and every function it calls
/// only computes too. It is a narrower word than a brain's "computes only" (H3,
/// [`patina_sema::purity`]), which may read the world and its component's vars and only
/// changes nothing, and than "predictable" (K3, [`super::predict`]), which may
/// change synced vars and ask the press's reaction: what client code may call has
/// to give the same answer on a machine that has only the values it was handed.
pub struct Computes<'a> {
    components: &'a [UnitSig],
    /// Each function of the mod whose body was read: `None` when it only
    /// computes, else its first clause.
    why: BTreeMap<(usize, usize), Option<String>>,
}

impl Computes<'_> {
    /// Why client code may not call function `func` of component `component`, as
    /// P0854's help; `None` when it may: a struct's or an extended type's, of this
    /// mod, that only computes.
    fn refusal(&self, component: usize, func: usize, qualified: &str) -> Option<String> {
        let c = self.components.get(component)?;
        let value = matches!(
            c.holder,
            Holder::Struct(_) | Holder::Extend(_) | Holder::Free
        );
        // A component's function runs where its component does, with its state:
        // the server's, however little of it this one reads.
        const COMPONENT: &str = "a component's function, and runs on the server with its \
             component: client code reads the synced vars of what it needs. A function \
             both sides run is a struct's, or one added to a type with `extend`, that \
             only computes.";
        match self.why.get(&(component, func)) {
            Some(None) if value => None,
            // Another client component's runs with that component's own vars.
            Some(_) if c.client.is_some() => Some(format!(
                "`{qualified}` is another client component's function: client code \
                 calls its own component's functions, and a struct's or an extended \
                 type's that only computes."
            )),
            Some(None) => Some(format!("`{qualified}` is {COMPONENT}")),
            Some(Some(clause)) if !value => {
                Some(format!("`{qualified}` {clause}. It is {COMPONENT}"))
            }
            Some(Some(clause)) => Some(format!(
                "`{qualified}` {clause}. Client code calls a function only when it only \
                 computes: it reads nothing but its parameters and `self`, and changes \
                 nothing."
            )),
            // No body of this mod's: another mod's function.
            None => Some(format!(
                "`{qualified}` is another mod's function: its code isn't here to show \
                 that it only computes, so client code can't call it."
            )),
        }
    }
}

/// Whether a host member, by its target, works a value out of the value it is
/// asked of and nothing else: a block position's parts and neighbours, the six
/// directions, and where and how far a trace's hit was.
fn host_computes(target: &str) -> bool {
    matches!(
        target,
        "guest:pos.x"
            | "guest:pos.y"
            | "guest:pos.z"
            | "guest:pos.above"
            | "guest:pos.below"
            | "guest:pos.north"
            | "guest:pos.south"
            | "guest:pos.east"
            | "guest:pos.west"
            | "guest:vec.up"
            | "guest:vec.down"
            | "guest:vec.north"
            | "guest:vec.south"
            | "guest:vec.east"
            | "guest:vec.west"
            | "guest:hit.point"
            | "guest:hit.distance"
            | "guest:vec.block"
            | "guest:pos.centre"
    )
}

/// A host member as code writes it: `world.spawn`, `Entity.position`.
fn host_name(prelude: &HostPrelude, m: &patina_sema::prelude::HostMember) -> String {
    // A member named on its own (`world`, `data`).
    if prelude.global(&m.name).is_some_and(|g| g.id == m.id) {
        return m.name.clone();
    }
    // One of a value named on its own is written through it: `world.spawn`.
    if let Some(g) = prelude.globals.iter().find(|g| g.result == m.receiver) {
        return format!("{}.{}", g.name, m.name);
    }
    match m.receiver {
        // A host type by its name, the handles too (`Entity.position`).
        patina_sema::ty::Ty::Host(h) => format!("{}.{}", prelude.type_name(h.id), m.name),
        _ => m.name.clone(),
    }
}

/// What a body does that is not computing, and the mod's functions it calls, in
/// source order.
fn does(b: &BodyIn<'_>, components: &[UnitSig], prelude: &HostPrelude) -> Vec<Does> {
    let comp = &components[b.component];
    let var = |i: usize| comp.vars.get(i).map_or("?", |v| v.name.as_str());
    let reads_var = |i: usize| format!("reads `{}`, a component's var", var(i));
    let changes_var = |i: usize| format!("changes `{}`, a component's var", var(i));
    let amount = || "makes or moves an amount, which is the server's".to_string();
    let random = || "asks `random`, which answers from the world's seed".to_string();
    let mut out: Vec<(u32, u32, Does)> = Vec::new();
    patina_sema::thir::walk(&b.body.stmts, &mut |node| {
        let (range, not) = match node {
            Node::Stmt(s) => {
                let not = match s {
                    Stmt::Assign {
                        place: Place::Var(i),
                        ..
                    } => Some(changes_var(*i)),
                    Stmt::Assign {
                        place: Place::BlockProp(_),
                        ..
                    } => Some("changes its block".to_string()),
                    Stmt::MapSet { var: i, .. } => Some(changes_var(*i)),
                    Stmt::ForMap { var: i, .. } => Some(reads_var(*i)),
                    Stmt::Emit { name, .. } => Some(format!("emits `{name}`")),
                    Stmt::Context { .. } => {
                        Some("has a `server { }` block, which only the server runs".to_string())
                    }
                    // Whether an entity has components is the world's to say.
                    Stmt::IfLet { with, .. } if !with.is_empty() => {
                        Some(format!("asks whether an entity has {}", with.join(", ")))
                    }
                    Stmt::Assign {
                        place: Place::Local(_),
                        ..
                    }
                    | Stmt::Let { .. }
                    | Stmt::If { .. }
                    | Stmt::IfLet { .. }
                    | Stmt::Expr(_)
                    | Stmt::Return { .. }
                    | Stmt::Fail { .. }
                    | Stmt::While { .. }
                    | Stmt::Break { .. }
                    | Stmt::Continue { .. }
                    | Stmt::For { .. }
                    | Stmt::ForIn { .. }
                    | Stmt::ForMapAt { .. }
                    | Stmt::Defer { .. } => None,
                };
                (s.range(), not)
            }
            Node::Expr(e) => {
                // Every kind is listed, with no arm for "the rest": a new kind is
                // not computing until it is said here to be.
                let not = match &e.kind {
                    ExprKind::Var(i) => Some(reads_var(*i)),
                    ExprKind::MapKey {
                        op: MapOp::Remove,
                        var: i,
                        ..
                    } => Some(changes_var(*i)),
                    ExprKind::MapKey { var: i, .. } | ExprKind::MapAll { var: i, .. } => {
                        Some(reads_var(*i))
                    }
                    ExprKind::ListEdit {
                        place: Place::Var(i),
                        ..
                    } => Some(changes_var(*i)),
                    ExprKind::ListEdit {
                        place: Place::BlockProp(_),
                        ..
                    } => Some("changes its block".to_string()),
                    ExprKind::Setting(i) => Some(format!(
                        "reads `{}`, a component's setting",
                        comp.settings.get(*i).map_or("?", |s| s.name.as_str())
                    )),
                    ExprKind::SelfEntity => {
                        Some("uses `entity`, the entity its component is on".to_string())
                    }
                    ExprKind::Host(h) if *h.node == super::nodes::TEAM => {
                        Some("uses `team`, the team it is on".to_string())
                    }
                    // A node of Manifold's not said here to compute.
                    ExprKind::Host(h) => Some(format!("uses `{}`", h.node.shown)),
                    ExprKind::Need(_) | ExprKind::NeedVar { .. } | ExprKind::NeedSetting { .. } => {
                        Some("reads a component it needs".to_string())
                    }
                    ExprKind::RemoteRead { .. } => {
                        Some("reads another entity's component".to_string())
                    }
                    // A placed thing's entity, and a kept player's body, are found
                    // in the world.
                    ExprKind::PlacedEntity(_) | ExprKind::BodyOf(_) => {
                        Some("looks an entity up in the world".to_string())
                    }
                    ExprKind::DataAll { .. } | ExprKind::DataRevision { .. } => {
                        Some("reads `data`, the mod's data files".to_string())
                    }
                    ExprKind::ModLoaded(_) => {
                        Some("asks the engine whether a mod loaded".to_string())
                    }
                    ExprKind::Print { .. } => Some("prints to the script log".to_string()),
                    ExprKind::AddComponent { component, .. } => Some(format!(
                        "adds `{}` to an entity",
                        components
                            .get(*component as usize)
                            .map_or("?", |c| c.name.as_str())
                    )),
                    ExprKind::HostCall { binding, .. } => match prelude.binding(*binding) {
                        Some(m) if m.target.as_deref().is_some_and(host_computes) => None,
                        // A name that holds nothing (`world`, `world.clock`): what
                        // is asked of it is the read, or the change.
                        Some(m)
                            if m.kind == MemberKind::Let
                                && matches!(
                                    m.result,
                                    patina_sema::ty::Ty::Host(h) if h.repr == patina_sema::ty::Repr::Unit
                                ) =>
                        {
                            None
                        }
                        Some(m) => {
                            let name = host_name(prelude, m);
                            Some(match (m.kind, m.reads) {
                                (MemberKind::Fn, true) => {
                                    format!("calls `{name}`, which reads the world")
                                }
                                (MemberKind::Let, true) => {
                                    format!("reads `{name}`, which is the world's to say")
                                }
                                (MemberKind::Fn, false) => {
                                    format!("calls `{name}`, which changes the world")
                                }
                                (MemberKind::Let, false) => {
                                    format!("asks `{name}`, which is the world's to say")
                                }
                                (MemberKind::Set, _) => {
                                    format!("sets `{name}`, which changes the world")
                                }
                            })
                        }
                        // A member no host has: nothing says it computes.
                        None => Some("calls the host".to_string()),
                    },
                    ExprKind::Call {
                        component, func, ..
                    } => {
                        out.push((
                            e.range.start,
                            e.range.end,
                            Does::Call(usize::from(*component), *func),
                        ));
                        None
                    }
                    ExprKind::RemoteCall {
                        component,
                        func,
                        qualified,
                        ..
                    } => {
                        let c = components.get(*component as usize);
                        let getter = c.and_then(|c| c.fns.get(*func)).and_then(|f| f.getter);
                        Some(match (c, getter) {
                            (Some(c), Some(patina_sema::items::Got::Var(i))) => format!(
                                "reads `{}.{}`, a component's var",
                                c.name,
                                c.vars.get(i).map_or("?", |v| v.name.as_str())
                            ),
                            (Some(c), Some(patina_sema::items::Got::Setting(i))) => format!(
                                "reads `{}.{}`, a component's setting",
                                c.name,
                                c.settings.get(i).map_or("?", |s| s.name.as_str())
                            ),
                            _ => format!("calls `{qualified}` on an entity"),
                        })
                    }
                    ExprKind::ScriptCall { .. } => {
                        Some("calls a `Script` another mod's data names".to_string())
                    }
                    ExprKind::Start { qualified, .. } => {
                        Some(format!("starts `{qualified}` as a task"))
                    }
                    ExprKind::Wait(_) => Some("waits".to_string()),
                    ExprKind::BlockProp(_) | ExprKind::BlockOf { .. } => {
                        Some("reads a block's property".to_string())
                    }
                    ExprKind::Random { .. } | ExprKind::RandomIn(_) | ExprKind::ListDraw { .. } => {
                        Some(random())
                    }
                    ExprKind::Mint { .. }
                    | ExprKind::AmountVar { .. }
                    | ExprKind::AmountHeld { .. }
                    | ExprKind::Destroy(_) => Some(amount()),
                    ExprKind::Query { .. } => {
                        Some("asks `world.all`, which reads the world".to_string())
                    }
                    ExprKind::TraitCall { name, .. } => Some(format!(
                        "calls `{name}` through a trait, on code it can't see"
                    )),
                    ExprKind::ThingEntity(_)
                    | ExprKind::ThingBlock(_)
                    | ExprKind::ThingOn(..)
                    | ExprKind::OwnThing { .. }
                    | ExprKind::ComponentOn(..) => Some("asks what an entity offers".to_string()),
                    ExprKind::Has { with, .. } => {
                        Some(format!("asks whether an entity has {}", with.join(", ")))
                    }
                    ExprKind::HeldItem(_) => {
                        Some("reads the item this machine's player holds".to_string())
                    }
                    ExprKind::OldField(_) => Some("reads `old`, a saved copy".to_string()),
                    // Values, and what is worked out of them.
                    ExprKind::Int(_)
                    | ExprKind::Float(_)
                    | ExprKind::Bool(_)
                    | ExprKind::Str(_)
                    | ExprKind::Asset(_)
                    | ExprKind::EnumCase(..)
                    | ExprKind::Local(_)
                    | ExprKind::EmptyList
                    | ExprKind::StrOp { .. }
                    | ExprKind::ListAdd { .. }
                    | ExprKind::ListAt { .. }
                    | ExprKind::ListItem { .. }
                    | ExprKind::ListSet { .. }
                    | ExprKind::ListEdit {
                        place: Place::Local(_),
                        ..
                    }
                    | ExprKind::Binary(..)
                    | ExprKind::Unary(..)
                    | ExprKind::None
                    | ExprKind::OptChain { .. }
                    | ExprKind::EnumName(_)
                    | ExprKind::TraitName(_)
                    | ExprKind::TraitNames(_)
                    | ExprKind::Interp(_)
                    | ExprKind::Try(_)
                    | ExprKind::OrElse { .. }
                    | ExprKind::OrExit { .. }
                    | ExprKind::Match { .. }
                    | ExprKind::If { .. }
                    | ExprKind::ToInt(..)
                    | ExprKind::Maths(..)
                    | ExprKind::BlockAs { .. }
                    | ExprKind::BlockCentre(_)
                    | ExprKind::BlockCell(_)
                    | ExprKind::ToFloat(_)
                    | ExprKind::Some(_)
                    | ExprKind::OptOr { .. }
                    | ExprKind::OptExit { .. }
                    | ExprKind::StructLit { .. }
                    | ExprKind::Field { .. }
                    | ExprKind::CaseValue { .. }
                    | ExprKind::VecOp(..)
                    | ExprKind::VecWith(..)
                    | ExprKind::ToTrait { .. }
                    | ExprKind::Count(_)
                    | ExprKind::ListFn { .. }
                    | ExprKind::MapAt { .. }
                    | ExprKind::MapPut { .. }
                    | ExprKind::MapAllOf { .. }
                    | ExprKind::EmptyMap
                    | ExprKind::MapOf(_)
                    | ExprKind::CaseIs { .. }
                    | ExprKind::CaseField { .. }
                    | ExprKind::RangeOf { .. }
                    | ExprKind::InRange { .. }
                    | ExprKind::ListOf(_)
                    | ExprKind::Error => None,
                };
                (e.range, not)
            }
        };
        if let Some(clause) = not {
            out.push((range.start, range.end, Does::Not(clause)));
        }
        true
    });
    // In source order: a statement is met before what is inside it, wherever in
    // it that stands.
    out.sort_by_key(|(start, end, _)| (*start, *end));
    out.into_iter().map(|(_, _, d)| d).collect()
}

/// Which of the mod's functions only compute ([`Computes`]), from their bodies and
/// closed over the calls between them, as which functions wait is
/// ([`patina_sema::items::mark_waits`]).
pub fn computes<'a>(
    components: &'a [UnitSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
) -> Computes<'a> {
    let own: Vec<((usize, usize), Vec<Does>)> = bodies
        .iter()
        .filter_map(|b| Some(((b.component, b.func?), b)))
        .filter(|(_, b)| {
            components
                .get(b.component)
                .is_some_and(|c| c.foreign.is_none())
        })
        .map(|(k, b)| (k, does(b, components, prelude)))
        .collect();
    let name = |c: usize, f: usize| {
        components
            .get(c)
            .and_then(|c| c.fns.get(f))
            .map_or("?", |f| f.qualified.as_str())
    };
    let known: Vec<(usize, usize)> = own.iter().map(|(k, _)| *k).collect();
    // The functions with a clause of their own code first; then, round by round,
    // each that calls one already found: so a clause never runs round a circle of
    // calls, and two functions that only call each other only compute.
    let mut why: BTreeMap<(usize, usize), Option<String>> = BTreeMap::new();
    loop {
        let mut found: Vec<((usize, usize), String)> = Vec::new();
        for (k, list) in &own {
            if why.contains_key(k) {
                continue;
            }
            let first = list.iter().find_map(|d| match d {
                Does::Not(clause) => Some(clause.clone()),
                Does::Call(c, f) => match why.get(&(*c, *f)) {
                    Some(Some(clause)) => Some(format!("calls `{}`, which {clause}", name(*c, *f))),
                    // A function with no body here: another mod's, whose code
                    // this one can't see.
                    _ if !known.contains(&(*c, *f)) => {
                        Some(format!("calls `{}`, another mod's function", name(*c, *f)))
                    }
                    // A component's function is its component's, whatever it does.
                    _ if components.get(*c).is_some_and(|c| {
                        !matches!(
                            c.holder,
                            Holder::Struct(_) | Holder::Extend(_) | Holder::Free
                        )
                    }) && *c != k.0 =>
                    {
                        Some(format!("calls `{}`, a component's function", name(*c, *f)))
                    }
                    _ => None,
                },
            });
            if let Some(clause) = first {
                found.push((*k, clause));
            }
        }
        if found.is_empty() {
            break;
        }
        for (k, clause) in found {
            why.insert(k, Some(clause));
        }
    }
    for k in known {
        why.entry(k).or_insert(None);
    }
    Computes { components, why }
}
