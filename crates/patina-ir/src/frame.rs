//! A component's state frame: where each var and setting lives in linear memory while
//! a run is working on it. The host backend fills the frame from the engine's parts
//! before a handler runs and writes it back after; code reads and writes the frame.
//! Every slot is eight bytes: an int is an `i64`, a float or quantity an `f64`, a bool
//! or enum case an `i32`, a string, asset key or part name its pointer and length as
//! two `i32`s. Vars come first, then settings.

use patina_sema::{ComponentSig, Ty};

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
}

impl FrameLayout {
    pub fn var(&self, i: usize) -> Slot {
        self.slots[i]
    }
    pub fn setting(&self, i: usize) -> Slot {
        self.slots[self.vars + i]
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
}

pub fn stored(ty: Ty) -> Stored {
    match ty {
        Ty::Int | Ty::Amount(_) | Ty::Task => Stored::I64,
        Ty::Host(h) if h.repr == patina_sema::Repr::Placed => Stored::I64,
        Ty::Opt(t) => stored(*t),
        Ty::Float | Ty::Angle | Ty::Time | Ty::Distance => Stored::F64,
        Ty::Bool | Ty::Enum(_) => Stored::I32,

        _ => Stored::Bytes,
    }
}

pub fn layout(component: &ComponentSig) -> FrameLayout {
    let mut slots: Vec<Slot> = component
        .vars
        .iter()
        .enumerate()
        .map(|(i, v)| Slot {
            var: i,
            ty: v.ty,
            offset: i as u32 * SLOT,
        })
        .collect();
    let vars = slots.len();
    for (j, s) in component.settings.iter().enumerate() {
        slots.push(Slot {
            var: j,
            ty: s.ty,
            offset: (vars + j) as u32 * SLOT,
        });
    }
    FrameLayout {
        size: slots.len() as u32 * SLOT,
        vars,
        slots,
    }
}
