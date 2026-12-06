//! Manifold's declaration kinds, as its code asks a unit which it is.
//!
//! The checker knows a unit by its kind's class ([`KindClass`]), which Manifold's
//! surface profile gives each of its words: a `component` is attached, a `block` per
//! handle, an `item` per handle with state, a `brush` a tool and a `gizmo for` a type
//! attached for one. Manifold declares one kind of each class, so its code asks the
//! class by the kind's name.

use patina_sema::UnitSig;
use patina_sema::kinds::KindClass;
use patina_sema::surface::SideRole;

/// Which of Manifold's kinds a unit is.
pub trait ManifoldKinds {
    /// A `block`: code a block type's cells run [B1].
    fn is_block(&self) -> bool;
    /// An `item`: code an item kind's stacks run [items-1].
    fn is_item(&self) -> bool;
    /// A `brush`: editor code a stroke runs [E2].
    fn is_brush(&self) -> bool;
    /// A `gizmo for` a component: editor code that draws it [E5].
    fn is_gizmo(&self) -> bool;
    /// Editor code: a brush or a gizmo [E1].
    fn is_editor(&self) -> bool;
}

impl ManifoldKinds for UnitSig {
    fn is_block(&self) -> bool {
        self.is(KindClass::PerHandle)
    }

    fn is_item(&self) -> bool {
        self.is(KindClass::PerHandleWithState)
    }

    fn is_brush(&self) -> bool {
        self.is(KindClass::Tool)
    }

    fn is_gizmo(&self) -> bool {
        self.is(KindClass::AttachmentFor)
    }

    fn is_editor(&self) -> bool {
        self.side == SideRole::Editor
    }
}
