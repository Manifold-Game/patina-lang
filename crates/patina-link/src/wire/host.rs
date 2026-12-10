//! A host's own value types across a call: written as its profile's `wire` says
//! (`FlatDecl::wire`; the specification's "Host value types"), each part from the
//! specification's primitives ([`super::prim`]). The core names no host's types
//! here: Manifold's point, block position and item stack are its profile's data.

use patina_host::types::{Slot, WirePart};
use patina_ir::build::{FnBuilder, l};
use patina_ir::{Expr, Local, MemTy};
use patina_sema::Repr;
use patina_sema::ty::FlatLayout;

use super::prim::*;

/// Whether `repr` is a host layout that declares how it is written.
pub(super) fn wired(repr: Repr) -> bool {
    repr.layout().is_some_and(|l| l.wire.is_some())
}

/// Each part with the first of its slots, in order.
fn parts(layout: &FlatLayout) -> impl Iterator<Item = (WirePart, Slot)> + '_ {
    let mut at = 0;
    layout.wire.iter().flatten().map(move |part| {
        let slot = layout.slots[at];
        at += part.slots();
        (*part, slot)
    })
}

/// How many floats follow `i` in a row (it included).
fn floats_from(layout: &FlatLayout, i: usize) -> usize {
    let wire = layout.wire.as_deref().unwrap_or(&[]);
    wire[i..]
        .iter()
        .take_while(|p| **p == WirePart::Float)
        .count()
}

/// [`super::room`] of a value of `layout`.
pub(super) fn room(
    layout: &FlatLayout,
    vals: &[Local],
    k: &mut usize,
    texts: &mut Vec<Local>,
) -> i32 {
    let mut total = 0;
    for (part, slot) in parts(layout) {
        total += match part {
            WirePart::Int => VARINT,
            WirePart::Float => FLOAT,
            WirePart::Bool => BOOL,
            WirePart::Varint | WirePart::Handle if slot == Slot::I32 => VARINT32,
            WirePart::Varint | WirePart::Handle => VARINT,
            WirePart::Text => {
                texts.push(vals[*k + 1]);
                VARINT
            }
        };
        *k += part.slots();
    }
    total
}

/// [`super::encode`] of a value of `layout`. A run of floats is stored at its
/// offsets and `p` moved once, past them all.
pub(super) fn encode(
    b: &mut FnBuilder,
    layout: &FlatLayout,
    vals: &[Local],
    k: &mut usize,
    p: Local,
) {
    let mut run = 0;
    for (i, (part, slot)) in parts(layout).enumerate() {
        let v = vals[*k];
        match part {
            WirePart::Float if run > 0 => {}
            WirePart::Float => {
                run = floats_from(layout, i);
                for j in 0..run {
                    b.store(MemTy::F64, l(p), (8 * j) as u32, l(vals[*k + j]));
                }
                advance(b, p, FLOAT * run as i32);
            }
            WirePart::Int => put_int(b, p, v),
            WirePart::Bool => put_bool(b, p, v),
            WirePart::Varint | WirePart::Handle if slot == Slot::I32 => put_varint32(b, p, v),
            WirePart::Varint | WirePart::Handle => put_varint(b, p, l(v)),
            WirePart::Text => put_text(b, p, v, vals[*k + 1]),
        }
        if part == WirePart::Float {
            run -= 1;
        }
        *k += part.slots();
    }
}

/// [`super::decode`] of a value of `layout`, as [`encode`] wrote it.
pub(super) fn decode(
    b: &mut FnBuilder,
    layout: &FlatLayout,
    outs: &[Local],
    k: &mut usize,
    p: Local,
) {
    let mut run = 0;
    for (i, (part, slot)) in parts(layout).enumerate() {
        let out = outs[*k];
        match part {
            WirePart::Float if run > 0 => {}
            WirePart::Float => {
                run = floats_from(layout, i);
                for j in 0..run {
                    let v = b.load(MemTy::F64, l(p), (8 * j) as u32);
                    b.assign(outs[*k + j], Expr::Op(l(v)));
                }
                advance(b, p, FLOAT * run as i32);
            }
            WirePart::Int => get_int(b, p, out),
            WirePart::Bool => get_bool(b, p, out),
            WirePart::Varint | WirePart::Handle if slot == Slot::I32 => get_varint32(b, p, out),
            WirePart::Varint | WirePart::Handle => get_varint(b, p, out),
            WirePart::Text => get_text(b, p, out, outs[*k + 1]),
        }
        if part == WirePart::Float {
            run -= 1;
        }
        *k += part.slots();
    }
}
