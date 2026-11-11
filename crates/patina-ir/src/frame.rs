//! A component's state frame: where each var lives in linear memory while a run is
//! working on it. The host backend fills the frame from the engine's parts before a
//! handler runs and writes it back after; handler code reads and writes the frame.
//! Every slot is eight bytes: an int is an `i64`, a bool an `i32`, a string its
//! pointer and length as two `i32`s.

use patina_sema::{ComponentSig, Ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub var: usize,
    pub ty: Ty,
    pub offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FrameLayout {
    pub slots: Vec<Slot>,
    pub size: u32,
}

pub const SLOT: u32 = 8;

pub fn layout(component: &ComponentSig) -> FrameLayout {
    let slots: Vec<Slot> = component
        .vars
        .iter()
        .enumerate()
        .map(|(i, v)| Slot {
            var: i,
            ty: v.ty,
            offset: i as u32 * SLOT,
        })
        .collect();
    FrameLayout {
        size: slots.len() as u32 * SLOT,
        slots,
    }
}
