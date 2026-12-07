//! A component's state frame: where each var and setting lives in linear memory while
//! a run is working on it. The host backend fills the frame from the engine's parts
//! before a handler runs and writes it back after; code reads and writes the frame.
//! Every slot is eight bytes: an int is an `i64`, a float or quantity an `f64`, a bool
//! or enum case an `i32`, a string, asset key or part name its pointer and length as
//! two `i32`s. Vars come first, then settings.
//!
//! A component with a map or list var has one more slot at the end: which vars the run has
//! written ([`FrameLayout::dirty`]), a bit a var (`1 << (var % 64)`). Writing a part
//! back re-encodes it to see whether it changed, which for a map is the whole map; a
//! part none of whose vars was written is left as it is instead. A bit is never
//! cleared during a run, so a part can only be thought changed when it is not.

use patina_sema::kinds::KindClass;
use patina_sema::{Ty, UnitSig};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    /// The var's index, or the setting's (counted after the vars).
    pub var: usize,
    pub ty: Ty,
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FrameLayout {
    pub slots: Vec<Slot>,
    /// How many of the slots are vars; the settings follow.
    pub vars: usize,
    pub size: u32,
    /// Where the vars the run wrote are marked, in a component with a map or list
    /// var.
    pub dirty: Option<u32>,
    /// A frame of a unit of the tool class ([`KindClass::Tool`], Manifold's brush)
    /// [E3; rung 16]: its code runs in the tool's sandbox, where a value of the
    /// tool's value type is the host's value and its type (two `i32`s, where an asset
    /// key's pointer and length are), named through the tool's table
    /// ([`crate::lower::Names::tool_value`]), and `random` draws from the tool's seed.
    pub tool: bool,
}

impl FrameLayout {
    pub fn var(&self, i: usize) -> Slot {
        self.slots[i]
    }
    pub fn setting(&self, i: usize) -> Slot {
        self.slots[self.vars + i]
    }

    /// A var's bit in [`Self::dirty`]'s word.
    pub fn dirty_bit(var: usize) -> u64 {
        1 << (var % 64)
    }
}

pub const SLOT: u32 = 8;

/// How a value of type `ty` is kept in a frame slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    I64,
    F64,
    I32,
    /// A pointer and a length.
    Bytes,
    /// Several flat values, one per eight-byte cell: a place, a struct, or a `T?`
    /// that says whether it is there [A4, F1].
    Cells(u32),
}

pub fn stored(ty: Ty) -> Stored {
    match ty {
        Ty::Int | Ty::Conserved(_) | Ty::Task | Ty::Moment => Stored::I64,
        t if t.is_clock() => Stored::I64,
        Ty::Host(h)
            if matches!(
                h.repr,
                patina_sema::Repr::Placed | patina_sema::Repr::Handle
            ) =>
        {
            Stored::I64
        }
        // A place, or a block's place [B6; areas].
        Ty::Host(h) if h.repr.layout().is_some_and(|l| l.vector) => {
            Stored::Cells(crate::lower::flat(ty).len() as u32)
        }
        Ty::Struct(_) | Ty::Payload(_) => Stored::Cells(crate::lower::flat(ty).len() as u32),
        // An entity: its handle in this run, and its lasting id.
        t if t.is_carrier() => Stored::Cells(2),
        Ty::Opt(t) if t.has_niche() => stored(*t),
        Ty::Opt(t) if matches!(stored(*t), Stored::Cells(_)) => {
            Stored::Cells(crate::lower::flat(ty).len() as u32)
        }
        // A key, text or number that may be missing (`let shared_by: TeamKind? =
        // Party`, `let cap: int? = 3`): whether it is there, then its value
        // [rung 13]. (Before optional settings no var could hold one.)
        Ty::Opt(_) => Stored::Cells(crate::lower::flat(ty).len() as u32),
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Squared(_) => Stored::F64,
        Ty::Bool | Ty::Enum(_) => Stored::I32,

        _ => Stored::Bytes,
    }
}

/// Text or an asset's key: carried as where its bytes are and how many.
pub fn text_like(ty: Ty) -> bool {
    matches!(ty, Ty::Str | Ty::Text)
        || matches!(ty, Ty::Host(h) if h.repr == patina_sema::Repr::Asset)
}

/// The cells a slot of type `ty` takes.
pub fn cells(ty: Ty) -> u32 {
    match stored(ty) {
        Stored::Cells(n) => n.max(1),
        _ => 1,
    }
}

pub fn layout(component: &UnitSig) -> FrameLayout {
    let mut slots: Vec<Slot> = Vec::new();
    let mut at = 0u32;
    for (i, v) in component.vars.iter().enumerate() {
        slots.push(Slot {
            var: i,
            ty: v.ty,
            offset: at,
        });
        at += cells(v.ty) * SLOT;
    }
    let vars = slots.len();
    for (j, s) in component.settings.iter().enumerate() {
        slots.push(Slot {
            var: j,
            ty: s.ty,
            offset: at,
        });
        at += cells(s.ty) * SLOT;
    }
    let dirty = component
        .vars
        .iter()
        .any(|v| matches!(v.ty, Ty::Map(_) | Ty::List(_)))
        .then_some(at);
    FrameLayout {
        size: at + dirty.map_or(0, |_| SLOT),
        vars,
        slots,
        dirty,
        tool: component.is(KindClass::Tool),
    }
}
