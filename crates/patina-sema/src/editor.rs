//! Editor code's members (decisions, "Editor code": E1 to E7): which host members a
//! `brush` and a `gizmo for` may call, and which they own, by target.
//!
//! The rules on editor code are Manifold's (`patina-manifold`'s dialect: a brush's
//! shape, a gizmo's component, and what editor code's bodies may do). What stays
//! here is what the checker and the language server still ask of them where a call
//! is resolved: s1's P0946, s2's P0947 and s3's P0948 (`check.rs`), and what an
//! editor offers in a brush or a gizmo.
// bridge(stage 4): these tables move to the host's profile and dialect with the
// checker's own editor rules.

use crate::items::Holder;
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
pub const GIZMO_DRAWS: &[&str] = &["guest:draw", "guest:draw.label", "guest:handle.drag"];

/// What a brush's code may call besides its own members: the world before the
/// stroke, a place's parts and steps, and a direction. The editor runs a brush in a
/// sandbox with no host to ask, so anything else can't run there (P0958).
pub const BRUSH_ALSO: &[&str] = &["guest:world", "guest:world.block_at"];

/// Whether a gizmo's code may call `target`: its members, the frame it draws into,
/// its entity's model and a part of it by name (`entity.model.part("hinge")`), and
/// what the compiled code works out itself (a place's parts and steps, a direction)
/// [E5; rung 18]. The editor runs it in a sandbox, as a brush.
pub fn gizmo_may_call(target: &str) -> bool {
    GIZMO_TARGETS.contains(&target)
        || matches!(target, "guest:draw" | "guest:model" | "guest:part")
        || target.starts_with("guest:pos.")
        || target.starts_with("guest:vec.")
}

/// Whether a brush's code may call `target`.
pub fn brush_may_call(target: &str) -> bool {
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
pub fn names_asset(ty: Ty) -> bool {
    match ty {
        Ty::Host(h) => h.repr == crate::ty::Repr::Asset,
        Ty::List(t) | Ty::Opt(t) => names_asset(*t),
        _ => false,
    }
}

/// Which kind of editor code owns the host member with `target`, if any.
pub fn editor_member(target: &str) -> Option<Holder> {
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

/// Whether code of `holder` may call the host member `m`, by the editor rules:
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
