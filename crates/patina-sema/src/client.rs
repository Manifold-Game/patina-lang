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
//! - a client component's `var` is each machine's own, so it can't be `sync`: P0857;
//! - a server component can't need a client component: P0858;
//! - outside client code, drawing and a model's drawn sockets are refused (P0860),
//!   and so are `me`, `camera` and `pointer` (P0859).
//!
//! Reading a need's var is checked where it is resolved (`check.rs`): a server-only
//! var is P0856, a `sync(owner)` or `sync(viewers)` one P0855. A write to a need's var
//! is q3's P0850.

use patina_syntax::TextRange;

use crate::diag::Diagnostic;
use crate::items::ComponentSig;
use crate::prelude::HostPrelude;
use crate::thir::{ExprKind, Node, Stmt, TypedBody};

/// One body of a component of the mod.
pub struct BodyIn<'a> {
    pub component: usize,
    pub body: &'a TypedBody,
    pub file: &'a str,
}

const LOOKS: &str = "Client code can only change how things look.";

fn refuse(range: TextRange, help: String) -> Diagnostic {
    Diagnostic::error("P0854", range, LOOKS).help(help)
}

/// The rules above, for the mod's own components and their bodies.
pub fn check(
    components: &[ComponentSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let is_client = |name: &str| {
        components
            .iter()
            .any(|c| c.name == name && c.client.is_some() && c.is_component())
    };
    for c in components
        .iter()
        .filter(|c| c.is_component() && c.foreign.is_none())
    {
        if c.client.is_some() {
            // A client component's vars are each machine's own: never synced.
            for v in c
                .vars
                .iter()
                .filter(|v| v.audience != crate::items::Audience::Server)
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
            crate::thir::walk(&b.body.stmts, &mut |node| {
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
        if b.body.kind == crate::thir::BodyKind::Handler && b.body.event != "frame" {
            crate::thir::walk(&b.body.stmts, &mut |node| {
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
        crate::thir::walk(&b.body.stmts, &mut |node| {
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
                    ExprKind::Call {
                        component,
                        qualified,
                        ..
                    } if usize::from(*component) != b.component => Some((
                        e.range,
                        format!(
                            "`{qualified}` is server code: client code reads the synced vars of \
                             what it needs, and never runs its functions."
                        ),
                    )),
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
