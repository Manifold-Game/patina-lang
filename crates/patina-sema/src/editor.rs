//! Editor code (decisions, "Editor code": E1 to E7): what a `brush` and a `gizmo for`
//! may do, checked over the mod's signatures and over typed bodies.
//!
//! A brush paints the world in the editor. Its settings are the stroke's options; it
//! hears `on stroke(area: BrushArea)`, or answers one position at a time with `fn
//! cell(at: BlockPos, now: Block) -> Block?`. It changes the world through the stroke
//! (`edit.`), never directly, so the stroke previews, commits as one change and undoes
//! in one step; `cell` only works things out, so the editor runs it on many positions
//! at once [E2 to E4].
//!
//! A gizmo draws handles on every entity with its component, each editor frame (`on
//! draw(selected: bool)`). It reads the component's settings and its parts' places,
//! draws, and ties handles to settings; it changes nothing else [E5]. It runs on the
//! editor's machine, which has the settings and not the game's state [rung 18].
//!
//! The rules here, each an error at its line:
//!
//! - a gizmo's component is one of the mod's components: P0945; its settings and vars
//!   are copied into the gizmo, which names them bare;
//! - a brush hears `on stroke`, or has `fn cell`, not both and not neither: P0943;
//!   `cell`'s parameters and result are `(at: BlockPos, now: Block) -> Block?`, and a
//!   `mask`'s `(at: BlockPos, now: Block) -> bool`: P0944; a `cell` brush's own `fn mask`
//!   narrows where it paints, and an `on stroke` brush has none, nor is a brush only a
//!   mask: P0953 [E3; brush-mask];
//! - editor code's members (`edit`, `BrushArea`, `handle`, a part's `position`, a
//!   label) outside editor code, and a gizmo's in a brush or a brush's in a gizmo:
//!   P0949;
//! - editor code doesn't wait, start a task or emit: P0951;
//! - a gizmo changes nothing but a setting, by a handle: P0950;
//! - a gizmo reads its component's settings, not its vars, which are the running
//!   game's (the editor's machine has none): P0959 [rung 18, q6]; nor a setting that
//!   names an asset, whose key the editor's sandbox can't look up: P0969;
//! - a handle is tied where it is drawn, `handle.arc(…).drag(sets: …)`: P0968;
//! - `cell` and `mask` read only `at` and `now`: P0954;
//! - a brush calls only what the editor's sandbox has, prints nothing yet and puts
//!   no block in text: P0958.
//!
//! Said where they are resolved, at their own words (`check.rs`): a brush's change to
//! the world is s1's P0946, `edit` in `cell` s2's P0947, and a handle that names state
//! s3's P0948.

use patina_syntax::TextRange;

use crate::diag::Diagnostic;
use crate::items::{ComponentSig, Holder};
use crate::prelude::HostPrelude;
use crate::thir::{ExprKind, Node, Stmt, TypedBody};
use crate::ty::Ty;

/// The prelude targets of a brush's members: the stroke and what it covered, the
/// ground and a block's traits [E2, E4].
pub const BRUSH_TARGETS: &[&str] = &[
    "guest:edit",
    "guest:edit.set",
    "guest:edit.place",
    "guest:edit.clear",
    "guest:edit.get",
    "guest:area.scatter",
    "guest:area.cells",
    "guest:area.contains",
    "guest:world.surface_at",
    "guest:block.has_trait",
];

/// The prelude targets of a gizmo's members: its handles, a part's place and a label
/// [E5].
pub const GIZMO_TARGETS: &[&str] = &[
    "guest:handle",
    "guest:handle.arc",
    "guest:handle.arrow",
    "guest:handle.point",
    "guest:handle.box",
    "guest:handle.drag",
    "guest:part.position",
    "guest:draw.label",
];

/// What a gizmo may call that isn't a read: the frame it draws into, a label, and
/// a handle's drag.
const GIZMO_DRAWS: &[&str] = &["guest:draw", "guest:draw.label", "guest:handle.drag"];

/// What a brush's code may call besides its own members: the world before the
/// stroke, a place's parts and steps, and a direction. The editor runs a brush in a
/// sandbox with no host to ask, so anything else can't run there (P0958).
const BRUSH_ALSO: &[&str] = &["guest:world", "guest:world.block_at"];

/// Whether a gizmo's code may call `target`: its members, the frame it draws into,
/// its entity's model and a part of it by name (`entity.model.part("hinge")`), and
/// what the compiled code works out itself (a place's parts and steps, a direction)
/// [E5; rung 18]. The editor runs it in a sandbox, as a brush.
fn gizmo_may_call(target: &str) -> bool {
    GIZMO_TARGETS.contains(&target)
        || matches!(target, "guest:draw" | "guest:model" | "guest:part")
        || target.starts_with("guest:pos.")
        || target.starts_with("guest:vec.")
}

/// Whether a brush's code may call `target`.
fn brush_may_call(target: &str) -> bool {
    BRUSH_TARGETS.contains(&target)
        || BRUSH_ALSO.contains(&target)
        || target.starts_with("guest:pos.")
        || target.starts_with("guest:vec.")
}

/// The `edit` global: the stroke [E4].
pub const EDIT: &str = "guest:edit";

/// A gizmo's `sets:`: the handle's drag [E5].
pub const DRAG: &str = "guest:handle.drag";

/// Whether a value of type `ty` names an asset (a key, or a list or an option of
/// them): its id is the world's, and only the host can give its key.
fn names_asset(ty: Ty) -> bool {
    match ty {
        Ty::Host(h) => h.repr == crate::ty::Repr::Asset,
        Ty::List(t) | Ty::Opt(t) => names_asset(*t),
        _ => false,
    }
}

/// Each gizmo's component, found in the mod, and its settings and vars copied into the
/// gizmo, which reads them by their bare names [E5]. A gizmo whose component isn't one
/// of the mod's is an error at the name.
pub fn gizmo_targets(components: &mut [ComponentSig]) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for gi in 0..components.len() {
        let Some((target, at)) = components[gi].gizmo_for.clone() else {
            continue;
        };
        // The mod's own, or a dependency's `pub` one, whose settings its surface gives
        // [E5; ladder-on-base C2].
        let found = components
            .iter()
            .position(|c| c.name == target && c.is_component());
        match found {
            Some(ci) => {
                let (settings, vars) =
                    (components[ci].settings.clone(), components[ci].vars.clone());
                components[gi].settings = settings;
                components[gi].vars = vars;
            }
            None => {
                let what = match components.iter().find(|c| c.name == target) {
                    Some(c) if c.is_block() => {
                        format!("`{target}` is a block: a gizmo is for a component")
                    }
                    Some(c) if c.foreign.is_some() => format!(
                        "`{target}` is another mod's component: a gizmo for one isn't built in this compiler yet"
                    ),
                    Some(_) => format!("`{target}` isn't a component: a gizmo is for one"),
                    None => format!("there is no component `{target}` in this mod"),
                };
                out.push((
                    components[gi].file.clone(),
                    Diagnostic::error("P0945", at, what),
                ));
            }
        }
    }
    out
}

/// A brush's shape [E2, E3]: `on stroke` or `fn cell`, and `cell`'s signature.
pub fn check_brushes(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    for b in components
        .iter()
        .filter(|c| c.is_brush() && c.foreign.is_none())
    {
        let stroke = b.handlers.iter().find(|h| h.event == "stroke");
        let cell = b.fns.iter().find(|f| f.name == "cell");
        let mask = b.fns.iter().find(|f| f.name == "mask");
        // The stroke resolves a list of blueprints, an option; one blueprint isn't.
        let blueprint = prelude.host_ty("Blueprint");
        for s in b
            .settings
            .iter()
            .filter(|s| blueprint.is_some() && Some(s.ty) == blueprint)
        {
            out.push((
                b.file.clone(),
                Diagnostic::error(
                    "P0958",
                    s.name_range,
                    "a brush takes its blueprints as a list, `[Blueprint]`: one alone isn't built in this compiler yet",
                )
                .help("the editor resolves a brush's blueprints from a list option when a stroke starts"),
            ));
        }
        // A brush's own mask narrows where its `cell` paints [E3; brush-mask]. An
        // `on stroke` brush decides where it writes in its own code, and Enki writes
        // its placements' cells, which no mask in the brush could narrow.
        if let (Some(mask), Some(s)) = (mask, stroke) {
            out.push((
                b.file.clone(),
                Diagnostic::error(
                    "P0953",
                    mask.name_range,
                    format!(
                        "`{}` hears `on stroke`, which has no `mask`: a mask narrows a `cell` brush",
                        b.name
                    ),
                )
                .label(s.event_range, "the stroke's handler")
                .help("decide in `on stroke` where it writes (`area.contains`, `world.block_at`), or answer each position with `fn cell`"),
            ));
        }
        // A brush of only a mask: a mask narrows a `cell` brush, and Enki's own masks
        // aren't written in Patina yet (they stay Lua) [E3; decisions, brush code].
        if let (Some(mask), None, None) = (mask, stroke, cell) {
            out.push((
                b.file.clone(),
                Diagnostic::error(
                    "P0953",
                    mask.name_range,
                    format!(
                        "`{}` has only a `mask`: a mask narrows where a `cell` brush paints, and Enki's own masks aren't written in Patina yet",
                        b.name
                    ),
                )
                .help("give the brush `fn cell(at: BlockPos, now: Block) -> Block?`, which the mask narrows; a mask of its own stays an Enki Lua mask for now"),
            ));
        }
        match (stroke, cell) {
            (Some(s), Some(c)) => out.push((
                b.file.clone(),
                Diagnostic::error(
                    "P0943",
                    c.name_range,
                    format!(
                        "`{}` answers each position with `cell`, and hears `on stroke` too: a brush does one or the other",
                        b.name
                    ),
                )
                .label(s.event_range, "the stroke's handler")
                .help("`fn cell` paints every position under the brush; `on stroke` works out the whole stroke"),
            )),
            (None, None) if mask.is_none() => out.push((
                b.file.clone(),
                Diagnostic::error(
                    "P0943",
                    b.name_range,
                    format!("`{}` paints nothing: a brush hears `on stroke` or has `fn cell`", b.name),
                )
                .help("`fn cell(at: BlockPos, now: Block) -> Block?` answers one position; `on stroke(area: BrushArea)` the whole stroke"),
            )),
            _ => {}
        }
        let pos = prelude.host_ty("BlockPos");
        let block = prelude.host_ty("Block");
        let params_ok = |f: &crate::items::FnSig| {
            f.params.len() == 2
                && f.params
                    .iter()
                    .zip([pos, block])
                    .all(|(p, want)| Some(p.ty) == want || p.ty.is_error())
        };
        if let Some(c) = cell {
            let ret_ok = c.ret.is_error() || Some(c.ret) == block.map(Ty::opt);
            if !params_ok(c) || !ret_ok || c.fails.is_some() {
                out.push((
                    b.file.clone(),
                    Diagnostic::error(
                        "P0944",
                        c.name_range,
                        "a brush's `cell` is `fn cell(at: BlockPos, now: Block) -> Block?`",
                    )
                    .help("it is given the position and the block there, and gives the block it becomes, or `none` to leave it"),
                ));
            }
        }
        if let Some(m) = mask {
            let ret_ok = m.ret.is_error() || m.ret == Ty::Bool;
            if !params_ok(m) || !ret_ok || m.fails.is_some() {
                out.push((
                    b.file.clone(),
                    Diagnostic::error(
                        "P0944",
                        m.name_range,
                        "a brush's `mask` is `fn mask(at: BlockPos, now: Block) -> bool`",
                    )
                    .help("it is given the position and the block there, and gives whether the brush paints it"),
                ));
            }
        }
    }
    out
}

/// One body of a component of the mod.
pub struct BodyIn<'a> {
    pub component: usize,
    pub body: &'a TypedBody,
    pub file: &'a str,
    /// The function it is, if it is one (`cell`).
    pub function: Option<&'a str>,
}

fn editor_member(target: &str) -> Option<Holder> {
    if BRUSH_TARGETS.contains(&target) {
        Some(Holder::Brush)
    } else if GIZMO_TARGETS.contains(&target) {
        Some(Holder::Gizmo)
    } else {
        None
    }
}

/// The one event editor code of `holder` hears: a brush's `stroke`, a gizmo's
/// `draw` [E2, E5]. No other code hears either; other code has none of its own.
pub fn own_event(holder: Holder) -> Option<&'static str> {
    match holder {
        Holder::Brush => Some("stroke"),
        Holder::Gizmo => Some("draw"),
        _ => None,
    }
}

/// Whether code of `holder` may call the host member `m`, by [`check`]'s rules:
/// editor code's members only in their own kind of editor code (P0949), a brush
/// only what the editor's sandbox has (P0958), a gizmo only what its sandbox reads
/// (P0958) and what draws or drags (P0950). What the language server offers there.
pub fn may_call(holder: Holder, m: &crate::prelude::HostMember) -> bool {
    let target = m.target.as_deref().unwrap_or_default();
    if editor_member(target).is_some_and(|h| h != holder) {
        return false;
    }
    match holder {
        Holder::Brush => brush_may_call(target),
        Holder::Gizmo if m.reads => gizmo_may_call(target),
        Holder::Gizmo => GIZMO_DRAWS.contains(&target),
        _ => true,
    }
}

/// Whether code of `holder` may read its component's vars: a gizmo may not, since
/// the editor's machine has no game state (P0959) [rung 18, q6]. What the language
/// server offers there.
pub fn may_read_var(holder: Holder) -> bool {
    holder != Holder::Gizmo
}

/// Whether code of `holder` may read a setting of type `ty`: a gizmo not one that
/// names an asset, whose key its sandbox can't look up (P0969) [rung 18].
pub fn may_read_setting(holder: Holder, ty: Ty) -> bool {
    holder != Holder::Gizmo || !names_asset(ty)
}

/// The body rules above.
pub fn check(
    components: &[ComponentSig],
    prelude: &HostPrelude,
    bodies: &[BodyIn<'_>],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for b in bodies {
        let Some(comp) = components.get(b.component) else {
            continue;
        };
        let holder = comp.holder;
        // A brush's per-position code: `cell`, and its own `mask` [E3; brush-mask].
        let cell = comp.is_brush() && matches!(b.function, Some("cell" | "mask"));
        // Each handle's `sets:`: a setting, or s3's state, which the checker says
        // where it resolves it (P0948).
        let mut tied: Vec<TextRange> = Vec::new();
        if comp.is_gizmo() {
            crate::thir::walk(&b.body.stmts, &mut |node| {
                if let Node::Expr(e) = node
                    && let ExprKind::HostCall { binding, args, .. } = &e.kind
                    && let Some(m) = prelude.binding(*binding)
                    && m.target.as_deref() == Some(DRAG)
                    && let Some(at) = m.params.iter().position(|p| p.name == "sets")
                    && let Some(a) = args.get(at)
                {
                    tied.push(a.range);
                }
                true
            });
        }
        crate::thir::walk(&b.body.stmts, &mut |node| {
            let mut refuse = |code: &'static str, at: TextRange, message: String, help: &str| {
                out.push(
                    Diagnostic::error(code, at, message)
                        .help(help.to_string())
                        .in_file(b.file),
                );
            };
            match node {
                Node::Expr(e) => match &e.kind {
                    ExprKind::HostCall {
                        binding, receiver, ..
                    } => {
                        let Some(m) = prelude.binding(*binding) else {
                            return true;
                        };
                        let target = m.target.as_deref().unwrap_or_default();
                        match (editor_member(target), holder) {
                            (Some(Holder::Brush), Holder::Brush)
                            | (Some(Holder::Gizmo), Holder::Gizmo) => {}
                            (Some(Holder::Brush), _) => {
                                refuse(
                                    "P0949",
                                    e.range,
                                    format!(
                                        "`{}` is a brush's: it is about a stroke in the editor",
                                        m.name
                                    ),
                                    "write it in a `brush`",
                                );
                                return false;
                            }
                            (Some(_), _) => {
                                refuse(
                                    "P0949",
                                    e.range,
                                    format!("`{}` is a gizmo's: it draws in the editor", m.name),
                                    "write it in a `gizmo for` the component",
                                );
                                return false;
                            }
                            (None, _) => {}
                        }
                        // `cell` and `mask` are given their position and the block
                        // there: what is around it isn't read in this compiler [E3].
                        if cell && receiver.ty == prelude.host_ty("World").unwrap_or(Ty::Error) {
                            refuse(
                                "P0954",
                                e.range,
                                format!(
                                    "`{}` reads `at` and `now`: reading the world around it isn't built in this compiler yet",
                                    b.function.unwrap_or("cell")
                                ),
                                "a brush that reads around a position hears `on stroke`",
                            );
                            return false;
                        }
                        if comp.is_brush() && !brush_may_call(target) {
                            refuse(
                                "P0958",
                                e.range,
                                format!("a brush runs in the editor's sandbox, where `{}` isn't", m.name),
                                "a brush reads its options, its position, the block there and the world before the stroke, and computes",
                            );
                            return false;
                        }
                        // A handle is tied where it is drawn: `drag` ties the handle
                        // its receiver drew, and nothing else is one [rung 18].
                        if comp.is_gizmo() && target == DRAG {
                            let drawn = matches!(
                                &receiver.kind,
                                ExprKind::HostCall { binding, .. }
                                    if prelude
                                        .binding(*binding)
                                        .and_then(|h| h.target.as_deref())
                                        .is_some_and(|t| t.starts_with("guest:handle."))
                            );
                            if !drawn {
                                refuse(
                                    "P0968",
                                    e.range,
                                    "a handle is tied where it is drawn: `drag` follows the handle's own call".into(),
                                    "write it as `handle.arc(…).drag(sets: setting)`",
                                );
                                return false;
                            }
                        }
                        if comp.is_gizmo() && !gizmo_may_call(target) && m.reads {
                            refuse(
                                "P0958",
                                e.range,
                                format!("a gizmo runs in the editor's sandbox, where `{}` isn't", m.name),
                                "a gizmo reads its component's settings and its parts' places, and draws",
                            );
                            return false;
                        }
                        if comp.is_gizmo() && !m.reads && !GIZMO_DRAWS.contains(&target) {
                            refuse(
                                "P0950",
                                e.range,
                                format!("a gizmo changes nothing: `{}` would", m.name),
                                "a gizmo draws and ties handles to settings; dragging one sets its setting",
                            );
                            return false;
                        }
                    }
                    // A gizmo runs on the editor's machine, which has the
                    // component's settings and not its state [rung 18, q6].
                    ExprKind::Var(v) if comp.is_gizmo() && !tied.contains(&e.range) => {
                        let name = comp.vars.get(*v).map_or("?", |x| x.name.as_str());
                        refuse(
                            "P0959",
                            e.range,
                            format!(
                                "a gizmo reads its component's settings: `{name}` is state, which the running game has and the editor doesn't"
                            ),
                            "a gizmo draws from what a designer types in the inspector: its `let`s",
                        );
                        return false;
                    }
                    ExprKind::Setting(i)
                        if comp.is_gizmo()
                            && comp.settings.get(*i).is_some_and(|s| names_asset(s.ty)) =>
                    {
                        refuse(
                            "P0969",
                            e.range,
                            format!(
                                "a gizmo can't read `{}` in this compiler yet: it names an asset, and the editor's sandbox can't look its key up",
                                comp.settings[*i].name
                            ),
                            "a gizmo draws from its component's numbers, places, parts and choices",
                        );
                        return false;
                    }
                    ExprKind::Print { .. } if comp.is_editor() => {
                        let what = if comp.is_brush() { "a brush" } else { "a gizmo" };
                        refuse(
                            "P0958",
                            e.range,
                            format!("{what} runs in the editor's sandbox, where `print` isn't yet"),
                            if comp.is_brush() {
                                "a stroke that fails says its line and why"
                            } else {
                                "a gizmo that fails says its line and why, and draws nothing for that entity"
                            },
                        );
                        return false;
                    }
                    // A blueprint is named in a brush's settings, as a list option.
                    ExprKind::Asset(_)
                        if comp.is_brush() && Some(e.ty) == prelude.host_ty("Blueprint") =>
                    {
                        refuse(
                            "P0958",
                            e.range,
                            "a brush names its blueprints in a `[Blueprint]` setting, not in its code".into(),
                            "the editor resolves them when a stroke starts: `let trees: [Blueprint] = [@game:oak_small]`",
                        );
                        return false;
                    }
                    ExprKind::Interp(parts)
                        if comp.is_brush()
                            && parts.iter().any(|p| matches!(p, crate::thir::InterpPart::Value(v) if Some(v.ty) == prelude.host_ty("Block") || Some(v.ty) == prelude.host_ty("Blueprint"))) =>
                    {
                        refuse(
                            "P0958",
                            e.range,
                            "a block in a brush's text isn't built in this compiler yet: a brush sees a block's value, not its name".into(),
                            "compare it with a block instead: `now == @manifold:air`",
                        );
                        return false;
                    }
                    ExprKind::Wait(_) | ExprKind::Start { .. } if comp.is_editor() => {
                        refuse(
                            "P0951",
                            e.range,
                            "editor code doesn't wait or start a task: it works out a stroke or a frame at once".into(),
                            "a stroke is sliced across ticks by the editor, within its budget",
                        );
                        return false;
                    }
                    _ => {}
                },
                Node::Stmt(s) => match s {
                    Stmt::Emit { range, .. } if comp.is_editor() => {
                        refuse(
                            "P0951",
                            *range,
                            "editor code doesn't emit: its events would be heard in the game"
                                .into(),
                            "a brush changes the world through its stroke; a gizmo sets settings by its handles",
                        );
                        return false;
                    }
                    Stmt::Assign {
                        place: crate::thir::Place::Var(_),
                        range,
                        ..
                    } if comp.is_gizmo() => {
                        refuse(
                            "P0950",
                            *range,
                            "a gizmo changes nothing: its component's vars are the running game's"
                                .into(),
                            "a gizmo draws and ties handles to settings; dragging one sets its setting",
                        );
                        return false;
                    }
                    _ => {}
                },
            }
            true
        });
    }
    out
}
