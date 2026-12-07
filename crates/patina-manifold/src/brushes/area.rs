//! An `on stroke` brush [E2 to E4; rung 16, stage 7]: one call for the stroke's area
//! (Enki's `Targeting::Area`), and the members its code reads and writes, each a
//! function of the brush's own over the call's data, since a brush runs in the
//! editor's sandbox with no host to ask.
//!
//! - **`area.scatter(density:, spacing:)`**: a point on the top of each column the
//!   stroke's seed and the column draw, about `density` of them a square metre (a
//!   column's), none closer than `spacing` to one drawn before it in (x, z) order. The
//!   same stroke draws the same points on every machine, so the preview is the
//!   result.
//! - **`area.cells`** and **`area.contains(at)`**: the stroke's targets.
//! - **`world.surface_at(at)`**: the area's column under `at` (`AREA`, tag 6): its top
//!   (the highest block with air above it, water included), its block and the slope
//!   of the solid ground under it, in degrees; none outside the area, or where the
//!   column has no top or no solid ground.
//! - **`world.block_at(at)`**: the snapshot's block; none outside it or unloaded.
//! - **`block.has_trait(@t)`**: whether the block's value is in the trait's set
//!   (`TRAIT_SETS`, tag 5).
//! - **`edit.set`, `edit.clear`, `edit.place`**: the stroke's cell writes and its
//!   blueprint placements (`PLACEMENTS`, tag 7), in one emission order: a later one
//!   wins a cell.
//! - **`edit.get(at)`**: the stroke's own latest write to the cell, else the
//!   snapshot's block. It doesn't see the cells a placement will give.

use std::collections::BTreeMap;

use patina_host::BindingId;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
    runtime,
};

use super::{
    API_MAJOR, API_MINOR, FaultWords, PLACEMENTS, Sites, State, TYPE_OF, WRITE_MAX, advance, mix,
    words, write_bytes, write_fault, write_varint, write_zigzag,
};
use crate::bindings::{EditorMember, Lowering};

pub(crate) const SCATTER: &str = "patina.brush.area.scatter";
pub(super) const CELLS: &str = "patina.brush.area.cells";
pub(super) const CONTAINS: &str = "patina.brush.area.contains";
pub(super) const SURFACE_AT: &str = "patina.brush.world.surface_at";
pub(super) const BLOCK_AT: &str = "patina.brush.world.block_at";
pub(super) const HAS_TRAIT: &str = "patina.brush.block.has_trait";
pub(super) const SET: &str = "patina.brush.edit.set";
pub(super) const CLEAR: &str = "patina.brush.edit.clear";
pub(super) const PLACE: &str = "patina.brush.edit.place";
pub(super) const GET: &str = "patina.brush.edit.get";
const WRITE_SLOT: &str = "patina.brush.write_slot";
const PLACE_SLOT: &str = "patina.brush.place_slot";

/// Bytes of one target, read: x, y, z (`i32`s).
pub(super) const TARGET: i32 = 16;
/// Bytes of one column of the area, read: x, z, whether it has a top, the top's y and
/// block, whether it has a slope, and the slope in degrees (`i32`s).
pub(super) const COLUMN: i32 = 32;
/// Bytes of one cell write of the stroke: x, y, z, the value and its emission index.
pub(super) const WRITE: i32 = 24;
/// Bytes of one placement: the blueprint's number, x, y, z, turns and its emission
/// index.
pub(super) const PLACED: i32 = 24;
/// Most bytes one placement takes in the reply: a `u32`, three zigzag `i32`s, a byte
/// and a `u64`.
const PLACED_MAX: i32 = 5 + 5 * 3 + 1 + 10;

/// A stroke's draws start from its seed mixed with this, so they differ from a
/// column's draw for `scatter` at the same seed.
const STROKE_SALT: i64 = 0x5EED_0F57_0CE5_7A11;
/// `scatter`'s draw for a column: the seed and the place, mixed with this.
const SCATTER_SALT: i64 = 0x5CA7_7E25_D1CE_0001;
const GOLDEN: i64 = 0x9E37_79B9_7F4A_7C15_u64 as i64;
/// 2^-53: a draw's top 53 bits as a number from 0 up to 1.
const UNIT: f64 = 1.0 / 9_007_199_254_740_992.0;

/// Each member's function.
pub fn name_of(member: EditorMember) -> &'static str {
    match member {
        EditorMember::Scatter => SCATTER,
        EditorMember::Cells => CELLS,
        EditorMember::Contains => CONTAINS,
        EditorMember::SurfaceAt => SURFACE_AT,
        EditorMember::BlockAt => BLOCK_AT,
        EditorMember::HasTrait => HAS_TRAIT,
        EditorMember::Set => SET,
        EditorMember::Clear => CLEAR,
        EditorMember::Place => PLACE,
        EditorMember::Get => GET,
        // A gizmo's members are never a brush's (the checker holds them apart).
        EditorMember::Handle
        | EditorMember::Arc
        | EditorMember::Arrow
        | EditorMember::Point
        | EditorMember::Box
        | EditorMember::Drag
        | EditorMember::PartPosition
        | EditorMember::Label => unreachable!("a gizmo's member in a brush's code"),
    }
}

/// What each member takes and gives, flat: its receiver's values and its
/// arguments', then its result's.
fn sig(member: EditorMember) -> (Vec<ValTy>, Vec<ValTy>) {
    use ValTy::{F64, I32, I64};
    let pos = vec![I64, I64, I64];
    match member {
        EditorMember::Scatter => (vec![F64, F64], vec![I32, I32]),
        EditorMember::Cells => (vec![], vec![I32, I32]),
        EditorMember::Contains => (pos, vec![I32]),
        // `Surface?`: whether there is one, then its place, block and slope.
        EditorMember::SurfaceAt => (vec![F64, F64, F64], vec![I32, I64, I64, I64, I32, I32, F64]),
        EditorMember::BlockAt | EditorMember::Get => (pos, vec![I32, I32, I32]),
        EditorMember::HasTrait => (vec![I32, I32, I32, I32], vec![I32]),
        EditorMember::Set => (vec![I64, I64, I64, I32, I32], vec![]),
        EditorMember::Clear => (pos, vec![]),
        EditorMember::Place => (vec![I32, I32, I64, I64, I64, I64], vec![]),
        EditorMember::Handle
        | EditorMember::Arc
        | EditorMember::Arrow
        | EditorMember::Point
        | EditorMember::Box
        | EditorMember::Drag
        | EditorMember::PartPosition
        | EditorMember::Label => unreachable!("a gizmo's member in a brush's code"),
    }
}

/// Each brush's code calls its members, not the host's: the editor runs it in a
/// sandbox (the `pure` kernel profile). `brushes` are the brushes' names. Run before
/// the host's members are lowered.
pub fn lower_members(
    m: &mut Module,
    brushes: &[String],
    lowerings: &BTreeMap<BindingId, Lowering>,
) -> Result<(), String> {
    for f in &mut m.functions {
        if !brushes.iter().any(|b| super::of_brush(&f.name, b)) {
            continue;
        }
        let body = std::mem::take(&mut f.body);
        f.body = rewrite(body, &f.locals, lowerings, &f.name)?;
    }
    Ok(())
}

fn rewrite(
    body: Vec<Inst>,
    locals: &[ValTy],
    lowerings: &BTreeMap<BindingId, Lowering>,
    func: &str,
) -> Result<Vec<Inst>, String> {
    let mut out = Vec::with_capacity(body.len());
    for i in body {
        out.push(match i {
            Inst::HostCall {
                binding,
                args,
                results,
            } => {
                let member = match lowerings.get(&binding) {
                    Some(Lowering::Editor(member)) if member.brush() => Some(*member),
                    Some(Lowering::BlockAt) => Some(EditorMember::BlockAt),
                    _ => None,
                };
                match member {
                    Some(member) => {
                        shaped(member, &args, &results, locals, func)?;
                        Inst::Call {
                            callee: Callee::Func(name_of(member).into()),
                            args,
                            results,
                        }
                    }
                    None => Inst::HostCall {
                        binding,
                        args,
                        results,
                    },
                }
            }
            Inst::Block(b) => Inst::Block(rewrite(b, locals, lowerings, func)?),
            Inst::Loop(b) => Inst::Loop(rewrite(b, locals, lowerings, func)?),
            Inst::If {
                cond,
                then,
                otherwise,
            } => Inst::If {
                cond,
                then: rewrite(then, locals, lowerings, func)?,
                otherwise: rewrite(otherwise, locals, lowerings, func)?,
            },
            other => other,
        });
    }
    Ok(out)
}

/// A member's call has its member's shape, or the build says where it doesn't.
fn shaped(
    member: EditorMember,
    args: &[Operand],
    results: &[Local],
    locals: &[ValTy],
    func: &str,
) -> Result<(), String> {
    let ty = |o: &Operand| match o {
        Operand::Local(x) => locals[x.0 as usize],
        Operand::I64(_) => ValTy::I64,
        Operand::F64(_) => ValTy::F64,
        Operand::F32(_) => ValTy::F32,
        _ => ValTy::I32,
    };
    let given: Vec<ValTy> = args.iter().map(ty).collect();
    let got: Vec<ValTy> = results.iter().map(|r| locals[r.0 as usize]).collect();
    let (params, wants) = sig(member);
    if given != params || got != wants {
        return Err(format!(
            "`{func}` calls the editor's `{member:?}` with {given:?} for {got:?}, and it takes {params:?} for {wants:?}"
        ));
    }
    Ok(())
}

/// A member's function, made from the call's state.
type Make = fn(&State) -> Function;

/// Add the members the brushes' code calls, and what they call.
pub(super) fn add_members(m: &mut Module, st: &State) {
    let calls = |m: &Module, name: &str| {
        m.functions
            .iter()
            .any(|f| patina_link::scan::calls(&f.body, name))
    };
    let has = |m: &Module, name: &str| m.function(name).is_some();
    let made: Vec<(&str, Make)> = vec![
        (SCATTER, scatter_fn),
        (CELLS, cells_fn),
        (CONTAINS, contains_fn),
        (SURFACE_AT, surface_at_fn),
        (HAS_TRAIT, has_trait_fn),
        (SET, set_fn),
        (CLEAR, clear_fn),
        (PLACE, place_fn),
        (GET, get_fn),
        (BLOCK_AT, block_at_fn),
    ];
    for (name, make) in made {
        if calls(m, name) && !has(m, name) {
            let f = make(st);
            m.functions.push(f);
        }
    }
    if (calls(m, SET) || calls(m, CLEAR)) && !has(m, WRITE_SLOT) {
        let f = slot_fn(WRITE_SLOT, st.writes, st.writes_n, st.writes_cap, WRITE);
        m.functions.push(f);
    }
    if calls(m, PLACE) && !has(m, PLACE_SLOT) {
        let f = slot_fn(PLACE_SLOT, st.places, st.places_n, st.places_cap, PLACED);
        m.functions.push(f);
    }
}

fn g(id: GlobalId) -> Operand {
    Operand::Global(id)
}

fn add32(b: &mut FnBuilder, v: Local, by: i32) {
    b.assign(v, Expr::Bin(BinOp::Add, ValTy::I32, l(v), i32c(by)));
}

/// `base + i * size`.
fn row(b: &mut FnBuilder, base: Operand, i: Local, size: i32) -> Local {
    let at = b.bin32(BinOp::Mul, l(i), i32c(size));
    b.bin32(BinOp::Add, base, l(at))
}

/// The type of value `v` in the call's table.
fn type_of(b: &mut FnBuilder, st: &State, v: Local) -> Local {
    b.call_fn(
        TYPE_OF,
        vec![g(st.types), g(st.types_n), l(v)],
        &[ValTy::I32],
    )[0]
}

/// A draw from `0` up to `1` from the top 53 bits of `h`.
fn unit(b: &mut FnBuilder, h: Local) -> Local {
    let top = b.bin64(BinOp::ShrU, l(h), i64c(11));
    let f = b.un(UnOp::I64ToF64, ValTy::I64, l(top));
    b.set_f64_mul(f, UNIT)
}

trait F64Ops {
    fn set_f64_mul(&mut self, a: Local, by: f64) -> Local;
    fn f64_op(&mut self, op: BinOp, a: Operand, b: Operand) -> Local;
}

impl F64Ops for FnBuilder {
    fn set_f64_mul(&mut self, a: Local, by: f64) -> Local {
        self.f64_op(BinOp::Mul, l(a), Operand::F64(by.to_bits()))
    }
    fn f64_op(&mut self, op: BinOp, a: Operand, b: Operand) -> Local {
        let ty = match op {
            BinOp::LtS | BinOp::GeS | BinOp::Eq | BinOp::Ne => ValTy::I32,
            _ => ValTy::F64,
        };
        let out = self.local(ty);
        self.assign(out, Expr::Bin(op, ValTy::F64, a, b));
        out
    }
}

/// `world.block_at(x, y, z) -> (some, value, type)`: the snapshot's block; none
/// outside it or where it isn't loaded.
fn block_at_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(
        BLOCK_AT,
        vec![ValTy::I64; 3],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let pos = [b.param(0), b.param(1), b.param(2)];
    let cell = cell_of(&mut b, st, pos);
    let none = b.bin32(BinOp::LtS, l(cell), i32c(0));
    b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0), i32c(0)]));
    let at = row(&mut b, g(st.values), cell, 4);
    let v = b.load(MemTy::I32, l(at), 0);
    let t = type_of(&mut b, st, v);
    b.ret(vec![i32c(1), l(v), l(t)]);
    b.finish()
}

/// The snapshot's cell at `pos`, or -1 outside it or where it isn't loaded.
fn cell_of(b: &mut FnBuilder, st: &State, pos: [Local; 3]) -> Local {
    let mut inside = b.set(ValTy::I32, Expr::Op(i32c(1)));
    let mut rel = Vec::new();
    for (a, p) in pos.iter().enumerate() {
        let lo = b.un(UnOp::ExtendS, ValTy::I32, g(st.min[a]));
        let r = b.bin64(BinOp::Sub, l(*p), l(lo));
        let n = b.un(UnOp::ExtendU, ValTy::I32, g(st.size[a]));
        let ok = b.bin64(BinOp::LtU, l(r), l(n));
        inside = b.bin32(BinOp::And, l(inside), l(ok));
        rel.push(r);
    }
    let cell = b.set(ValTy::I32, Expr::Op(i32c(-1)));
    b.if_(l(inside), |b| {
        let sy = b.un(UnOp::ExtendU, ValTy::I32, g(st.size[1]));
        let sx = b.un(UnOp::ExtendU, ValTy::I32, g(st.size[0]));
        let r = b.bin64(BinOp::Mul, l(sy), l(rel[2]));
        let r = b.bin64(BinOp::Add, l(r), l(rel[1]));
        let c = b.bin64(BinOp::Mul, l(r), l(sx));
        let c = b.bin64(BinOp::Add, l(c), l(rel[0]));
        let c32 = b.un(UnOp::Wrap, ValTy::I64, l(c));
        b.assign(cell, Expr::Op(l(c32)));
        // Not loaded: nothing to read.
        let word = b.bin32(BinOp::ShrU, l(c32), i32c(6));
        let listed = b.bin32(BinOp::LtU, l(word), g(st.words));
        b.if_(l(listed), |b| {
            let at = row(b, g(st.missing), word, 8);
            let bits = b.load(MemTy::I64, l(at), 0);
            let bit = b.bin64(BinOp::And, l(c), i64c(63));
            let bit = b.bin64(BinOp::ShrU, l(bits), l(bit));
            let bit = b.bin64(BinOp::And, l(bit), i64c(1));
            let gone = b.un(UnOp::Wrap, ValTy::I64, l(bit));
            b.if_(l(gone), |b| b.assign(cell, Expr::Op(i32c(-1))));
        });
    });
    cell
}

/// `world.surface_at(x, y, z) -> (some, x, y, z, value, type, slope)`: the area's
/// column under the place, found by halves.
fn surface_at_fn(st: &State) -> Function {
    let (params, results) = sig(EditorMember::SurfaceAt);
    let mut b = FnBuilder::new(SURFACE_AT, params, results);
    let (x, z) = (b.param(0), b.param(2));
    let fx = b.un(UnOp::FFloor, ValTy::F64, l(x));
    let cx = b.un(UnOp::F64ToI64, ValTy::F64, l(fx));
    let fz = b.un(UnOp::FFloor, ValTy::F64, l(z));
    let cz = b.un(UnOp::F64ToI64, ValTy::F64, l(fz));
    let cx32 = b.un(UnOp::Wrap, ValTy::I64, l(cx));
    let cz32 = b.un(UnOp::Wrap, ValTy::I64, l(cz));
    let lo = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let hi = b.set(ValTy::I32, Expr::Op(g(st.cols_n)));
    let nothing = vec![
        i32c(0),
        i64c(0),
        i64c(0),
        i64c(0),
        i32c(0),
        i32c(0),
        Operand::F64(0),
    ];
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(lo), l(hi));
        b.emit(Inst::BrIf(l(done), 1));
        let mid = b.bin32(BinOp::Add, l(lo), l(hi));
        let mid = b.bin32(BinOp::ShrU, l(mid), i32c(1));
        let at = row(b, g(st.cols), mid, COLUMN);
        let rx = b.load(MemTy::I32, l(at), 0);
        let rz = b.load(MemTy::I32, l(at), 4);
        let same_x = b.bin32(BinOp::Eq, l(rx), l(cx32));
        let same_z = b.bin32(BinOp::Eq, l(rz), l(cz32));
        let found = b.bin32(BinOp::And, l(same_x), l(same_z));
        let nothing = nothing.clone();
        b.if_(l(found), |b| {
            let top = b.load(MemTy::I32, l(at), 8);
            let sloped = b.load(MemTy::I32, l(at), 20);
            let both = b.bin32(BinOp::And, l(top), l(sloped));
            let not = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(both)));
            b.if_(l(not), |b| b.ret(nothing));
            let y = b.load(MemTy::I32, l(at), 12);
            let y = b.un(UnOp::ExtendS, ValTy::I32, l(y));
            let v = b.load(MemTy::I32, l(at), 16);
            let t = type_of(b, st, v);
            let deg = b.load(MemTy::I32, l(at), 24);
            let deg = b.un(UnOp::ExtendU, ValTy::I32, l(deg));
            let deg = b.un(UnOp::I64ToF64, ValTy::I64, l(deg));
            let rad = b.set_f64_mul(deg, std::f64::consts::PI / 180.0);
            b.ret(vec![i32c(1), l(cx), l(y), l(cz), l(v), l(t), l(rad)]);
        });
        // Before it: x below, or x the same and z below.
        let x_before = b.bin32(BinOp::LtS, l(rx), l(cx32));
        let z_before = b.bin32(BinOp::LtS, l(rz), l(cz32));
        let z_before = b.bin32(BinOp::And, l(same_x), l(z_before));
        let before = b.bin32(BinOp::Or, l(x_before), l(z_before));
        b.if_else(
            l(before),
            |b| b.assign(lo, Expr::Bin(BinOp::Add, ValTy::I32, l(mid), i32c(1))),
            |b| b.assign(hi, Expr::Op(l(mid))),
        );
        b.emit(Inst::Br(0));
    });
    b.ret(nothing);
    b.finish()
}

/// `area.scatter(density, spacing) -> [Vec3]`: for each column with a top, in
/// (x, z) order, a draw from the stroke's seed and the column; under `density` it is
/// a point (somewhere on the column, on its top) unless it falls within `spacing` of
/// one taken before it.
fn scatter_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(
        SCATTER,
        vec![ValTy::F64, ValTy::F64],
        vec![ValTy::I32, ValTy::I32],
    );
    let (density, spacing) = (b.param(0), b.param(1));
    let n = b.set(ValTy::I32, Expr::Op(g(st.cols_n)));
    let room = b.bin32(BinOp::Mul, l(n), i32c(24));
    let room = b.bin32(BinOp::Add, l(room), i32c(24));
    let out = b.call_fn(runtime::ALLOC, vec![l(room), i32c(8)], &[ValTy::I32])[0];
    let taken = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let seed = b.load(MemTy::I64, g(st.seed), 0);
    let near = b.f64_op(BinOp::Mul, l(spacing), l(spacing));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = row(b, g(st.cols), i, COLUMN);
        add32(b, i, 1);
        let top = b.load(MemTy::I32, l(at), 8);
        b.if_(l(top), |b| {
            let x = b.load(MemTy::I32, l(at), 0);
            let x = b.un(UnOp::ExtendS, ValTy::I32, l(x));
            let z = b.load(MemTy::I32, l(at), 4);
            let z = b.un(UnOp::ExtendS, ValTy::I32, l(z));
            let hx = b.bin64(BinOp::Mul, l(x), i64c(GOLDEN));
            let hz = b.bin64(BinOp::Mul, l(z), i64c(0xC2B2_AE3D_27D4_EB4F_u64 as i64));
            let h = b.bin64(BinOp::Xor, l(hx), l(hz));
            let h = b.bin64(BinOp::Xor, l(h), l(seed));
            let h = b.bin64(BinOp::Xor, l(h), i64c(SCATTER_SALT));
            let h = mix(b, h);
            let u = unit(b, h);
            let drawn = b.f64_op(BinOp::LtS, l(u), l(density));
            b.if_(l(drawn), |b| {
                // Where on the column: two more draws.
                let h2 = b.bin64(BinOp::Add, l(h), i64c(GOLDEN));
                let h2 = mix(b, h2);
                let jx = unit(b, h2);
                let h3 = b.bin64(BinOp::Add, l(h2), i64c(GOLDEN));
                let h3 = mix(b, h3);
                let jz = unit(b, h3);
                let fx = b.un(UnOp::I64ToF64, ValTy::I64, l(x));
                let px = b.f64_op(BinOp::Add, l(fx), l(jx));
                let fz = b.un(UnOp::I64ToF64, ValTy::I64, l(z));
                let pz = b.f64_op(BinOp::Add, l(fz), l(jz));
                // None closer than `spacing` to a point taken before it.
                let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
                let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GeU, l(j), l(taken));
                    b.emit(Inst::BrIf(l(done), 1));
                    let p = row(b, l(out), j, 24);
                    add32(b, j, 1);
                    let ox = b.load(MemTy::F64, l(p), 0);
                    let oz = b.load(MemTy::F64, l(p), 16);
                    let dx = b.f64_op(BinOp::Sub, l(px), l(ox));
                    let dz = b.f64_op(BinOp::Sub, l(pz), l(oz));
                    let dx = b.f64_op(BinOp::Mul, l(dx), l(dx));
                    let dz = b.f64_op(BinOp::Mul, l(dz), l(dz));
                    let d = b.f64_op(BinOp::Add, l(dx), l(dz));
                    let close = b.f64_op(BinOp::LtS, l(d), l(near));
                    b.if_(l(close), |b| {
                        b.assign(ok, Expr::Op(i32c(0)));
                        b.emit(Inst::Br(2));
                    });
                    b.emit(Inst::Br(0));
                });
                b.if_(l(ok), |b| {
                    // On the top: a metre above the top block's floor.
                    let y = b.load(MemTy::I32, l(at), 12);
                    let y = b.un(UnOp::ExtendS, ValTy::I32, l(y));
                    let fy = b.un(UnOp::I64ToF64, ValTy::I64, l(y));
                    let py = b.f64_op(BinOp::Add, l(fy), Operand::F64(1.0f64.to_bits()));
                    let p = row(b, l(out), taken, 24);
                    b.store(MemTy::F64, l(p), 0, l(px));
                    b.store(MemTy::F64, l(p), 8, l(py));
                    b.store(MemTy::F64, l(p), 16, l(pz));
                    add32(b, taken, 1);
                });
            });
        });
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(out), l(taken)]);
    b.finish()
}

/// `area.cells -> [BlockPos]`: the stroke's targets.
fn cells_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(CELLS, vec![], vec![ValTy::I32, ValTy::I32]);
    let n = b.set(ValTy::I32, Expr::Op(g(st.targets_n)));
    let room = b.bin32(BinOp::Mul, l(n), i32c(24));
    let room = b.bin32(BinOp::Add, l(room), i32c(24));
    let out = b.call_fn(runtime::ALLOC, vec![l(room), i32c(8)], &[ValTy::I32])[0];
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let t = row(b, g(st.targets), i, TARGET);
        let p = row(b, l(out), i, 24);
        for a in 0..3 {
            let v = b.load(MemTy::I32, l(t), a * 4);
            let v = b.un(UnOp::ExtendS, ValTy::I32, l(v));
            b.store(MemTy::I64, l(p), a * 8, l(v));
        }
        add32(b, i, 1);
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(out), l(n)]);
    b.finish()
}

/// Whether target record `t` is at `pos`.
fn at_pos(b: &mut FnBuilder, t: Local, pos: [Local; 3]) -> Local {
    let mut same = b.set(ValTy::I32, Expr::Op(i32c(1)));
    for (a, p) in pos.iter().enumerate() {
        let v = b.load(MemTy::I32, l(t), a as u32 * 4);
        let v = b.un(UnOp::ExtendS, ValTy::I32, l(v));
        let eq = b.bin64(BinOp::Eq, l(v), l(*p));
        same = b.bin32(BinOp::And, l(same), l(eq));
    }
    same
}

/// `area.contains(x, y, z) -> bool`: whether the stroke targets the place.
fn contains_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(CONTAINS, vec![ValTy::I64; 3], vec![ValTy::I32]);
    let pos = [b.param(0), b.param(1), b.param(2)];
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), g(st.targets_n));
        b.emit(Inst::BrIf(l(done), 1));
        let t = row(b, g(st.targets), i, TARGET);
        add32(b, i, 1);
        let same = at_pos(b, t, pos);
        b.if_(l(same), |b| b.ret(vec![i32c(1)]));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(0)]);
    b.finish()
}

/// `block.has_trait(value, type, key, len) -> bool`: the trait's set (the brush's
/// trait of these words) holds the value, found by halves.
fn has_trait_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(HAS_TRAIT, vec![ValTy::I32; 4], vec![ValTy::I32]);
    let (v, key, len) = (b.param(0), b.param(2), b.param(3));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), g(st.traits_n));
        b.emit(Inst::BrIf(l(done), 1));
        let k = row(b, g(st.trait_keys), i, 8);
        let set = row(b, g(st.trait_sets), i, 8);
        add32(b, i, 1);
        let kw = b.load(MemTy::I32, l(k), 0);
        let kl = b.load(MemTy::I32, l(k), 4);
        let same = b.call_fn(
            runtime::STR_EQ,
            vec![l(key), l(len), l(kw), l(kl)],
            &[ValTy::I32],
        )[0];
        b.if_(l(same), |b| {
            let values = b.load(MemTy::I32, l(set), 0);
            let lo = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let hi = b.load(MemTy::I32, l(set), 4);
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(lo), l(hi));
                b.emit(Inst::BrIf(l(done), 1));
                let mid = b.bin32(BinOp::Add, l(lo), l(hi));
                let mid = b.bin32(BinOp::ShrU, l(mid), i32c(1));
                let at = row(b, l(values), mid, 4);
                let here = b.load(MemTy::I32, l(at), 0);
                let found = b.bin32(BinOp::Eq, l(here), l(v));
                b.if_(l(found), |b| b.ret(vec![i32c(1)]));
                let below = b.bin32(BinOp::LtU, l(here), l(v));
                b.if_else(
                    l(below),
                    |b| b.assign(lo, Expr::Bin(BinOp::Add, ValTy::I32, l(mid), i32c(1))),
                    |b| b.assign(hi, Expr::Op(l(mid))),
                );
                b.emit(Inst::Br(0));
            });
            b.ret(vec![i32c(0)]);
        });
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(0)]);
    b.finish()
}

/// `slot() -> place`: room for one more record of `size` bytes in the stroke's list
/// at `ptr` (`n` of `cap`), doubled when full.
fn slot_fn(name: &str, ptr: GlobalId, n: GlobalId, cap: GlobalId, size: i32) -> Function {
    let mut b = FnBuilder::new(name, vec![], vec![ValTy::I32]);
    let full = b.bin32(BinOp::GeU, g(n), g(cap));
    b.if_(l(full), |b| {
        let more = b.bin32(BinOp::Mul, g(cap), i32c(2));
        let small = b.bin32(BinOp::LtU, l(more), i32c(64));
        b.if_(l(small), |b| b.assign(more, Expr::Op(i32c(64))));
        let bytes = b.bin32(BinOp::Mul, l(more), i32c(size));
        let fresh = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
        let used = b.bin32(BinOp::Mul, g(n), i32c(size));
        b.emit(Inst::Copy {
            dst: l(fresh),
            src: g(ptr),
            len: l(used),
        });
        b.emit(Inst::SetGlobal(ptr, l(fresh)));
        b.emit(Inst::SetGlobal(cap, l(more)));
    });
    let at = b.bin32(BinOp::Mul, g(n), i32c(size));
    let at = b.bin32(BinOp::Add, g(ptr), l(at));
    let next = b.bin32(BinOp::Add, g(n), i32c(1));
    b.emit(Inst::SetGlobal(n, l(next)));
    b.ret(vec![l(at)]);
    b.finish()
}

/// The next emission index, taken.
fn emitted(b: &mut FnBuilder, st: &State) -> Local {
    let index = b.set(ValTy::I32, Expr::Op(g(st.emit)));
    let next = b.bin32(BinOp::Add, l(index), i32c(1));
    b.emit(Inst::SetGlobal(st.emit, l(next)));
    index
}

/// A cell write at `pos` of `value`.
fn write_cell(b: &mut FnBuilder, st: &State, pos: [Local; 3], value: Operand) {
    let at = b.call_fn(WRITE_SLOT, vec![], &[ValTy::I32])[0];
    for (a, p) in pos.iter().enumerate() {
        let v = b.un(UnOp::Wrap, ValTy::I64, l(*p));
        b.store(MemTy::I32, l(at), a as u32 * 4, l(v));
    }
    b.store(MemTy::I32, l(at), 12, value);
    let index = emitted(b, st);
    b.store(MemTy::I32, l(at), 16, l(index));
}

/// `edit.set(x, y, z, value, type)`.
fn set_fn(st: &State) -> Function {
    let (params, _) = sig(EditorMember::Set);
    let mut b = FnBuilder::new(SET, params, vec![]);
    let pos = [b.param(0), b.param(1), b.param(2)];
    let v = b.param(3);
    write_cell(&mut b, st, pos, l(v));
    b.ret(vec![]);
    b.finish()
}

/// `edit.clear(x, y, z)`: air written.
fn clear_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(CLEAR, vec![ValTy::I64; 3], vec![]);
    let pos = [b.param(0), b.param(1), b.param(2)];
    write_cell(&mut b, st, pos, g(st.air));
    b.ret(vec![]);
    b.finish()
}

/// `edit.place(blueprint, _, x, y, z, turns)`: a quarter turn `turns` times, so any
/// whole number of them is one of four.
fn place_fn(st: &State) -> Function {
    let (params, _) = sig(EditorMember::Place);
    let mut b = FnBuilder::new(PLACE, params, vec![]);
    let number = b.param(0);
    let pos = [b.param(2), b.param(3), b.param(4)];
    let turns = b.param(5);
    let at = b.call_fn(PLACE_SLOT, vec![], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(at), 0, l(number));
    for (a, p) in pos.iter().enumerate() {
        let v = b.un(UnOp::Wrap, ValTy::I64, l(*p));
        b.store(MemTy::I32, l(at), 4 + a as u32 * 4, l(v));
    }
    let t = b.un(UnOp::Wrap, ValTy::I64, l(turns));
    let t = b.bin32(BinOp::And, l(t), i32c(3));
    b.store(MemTy::I32, l(at), 16, l(t));
    let index = emitted(&mut b, st);
    b.store(MemTy::I32, l(at), 20, l(index));
    b.ret(vec![]);
    b.finish()
}

/// `edit.get(x, y, z) -> (some, value, type)`: the stroke's latest write to the cell,
/// else the snapshot's block.
fn get_fn(st: &State) -> Function {
    let mut b = FnBuilder::new(
        GET,
        vec![ValTy::I64; 3],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let pos = [b.param(0), b.param(1), b.param(2)];
    let i = b.set(ValTy::I32, Expr::Op(g(st.writes_n)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::Eq, l(i), i32c(0));
        b.emit(Inst::BrIf(l(done), 1));
        add32(b, i, -1);
        let w = row(b, g(st.writes), i, WRITE);
        let same = at_pos(b, w, pos);
        b.if_(l(same), |b| {
            let v = b.load(MemTy::I32, l(w), 12);
            let t = type_of(b, st, v);
            b.ret(vec![i32c(1), l(v), l(t)]);
        });
        b.emit(Inst::Br(0));
    });
    let out = b.call_fn(
        BLOCK_AT,
        vec![l(pos[0]), l(pos[1]), l(pos[2])],
        &[ValTy::I32, ValTy::I32, ValTy::I32],
    );
    b.ret(vec![l(out[0]), l(out[1]), l(out[2])]);
    b.finish()
}

/// The functions an area call's `on stroke` handler runs between.
pub(super) const STROKE_BEGIN: &str = "patina.brush.stroke_begin";
pub(super) const STROKE_REPLY: &str = "patina.brush.stroke_reply";

/// A brush's `on stroke`, once over the area: [`STROKE_BEGIN`], its handler (its
/// frame table `table`), then [`STROKE_REPLY`]'s reply returned.
pub(super) fn stroke_body(
    b: &mut FnBuilder,
    m: &Module,
    handler: &str,
    table: Local,
) -> Result<(), String> {
    let f = m
        .function(handler)
        .ok_or_else(|| format!("the brush's `on stroke` (`{handler}`) isn't in the module"))?;
    if f.params.len() != patina_ir::lower::HANDLER_PREFIX.len() {
        return Err(format!(
            "the brush's `on stroke` (`{handler}`) takes {} values, and the area is none",
            f.params.len()
        ));
    }
    let results = f.results.clone();
    b.call_fn(STROKE_BEGIN, vec![], &[]);
    b.call_fn(handler, vec![l(table), i64c(0), i64c(0)], &results);
    let reply = b.call_fn(STROKE_REPLY, vec![], &[ValTy::I32, ValTy::I32, ValTy::I32]);
    b.ret(vec![l(reply[0]), l(reply[1]), l(reply[2])]);
    Ok(())
}

/// `patina.brush.stroke_begin()`: an area call starts: `random` draws in turn from
/// the stroke's seed, and no write or placement is made yet.
pub(super) fn stroke_begin_fn(st: State) -> Function {
    let mut b = FnBuilder::new(STROKE_BEGIN, vec![], vec![]);
    let seed = b.load(MemTy::I64, g(st.seed), 0);
    let s = b.bin64(BinOp::Xor, l(seed), i64c(STROKE_SALT));
    let s = mix(&mut b, s);
    b.store(MemTy::I64, g(st.rng), 0, l(s));
    for id in [
        st.writes,
        st.writes_n,
        st.writes_cap,
        st.places,
        st.places_n,
        st.places_cap,
        st.emit,
    ] {
        b.emit(Inst::SetGlobal(id, i32c(0)));
    }
    b.finish()
}

/// `patina.brush.stroke_reply() -> (1, ptr, len)`: an area call's reply, version
/// 1.1: its writes and placements, or its fault.
pub(super) fn stroke_reply_fn(m: &mut Module, st: State, sites: &Sites) -> Function {
    let fault = FaultWords {
        code: words(m, "patina.fault"),
        key: words(m, super::manifold_plain_key()),
        text: words(m, "text"),
    };
    let mut b = FnBuilder::new(
        STROKE_REPLY,
        vec![],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let writes = b.set(ValTy::I32, Expr::Op(g(st.writes_n)));
    let places = b.set(ValTy::I32, Expr::Op(g(st.places_n)));
    let room = b.bin32(BinOp::Mul, l(writes), i32c(WRITE_MAX));
    let more = b.bin32(BinOp::Mul, l(places), i32c(PLACED_MAX));
    let room = b.bin32(BinOp::Add, l(room), l(more));
    let room = b.bin32(BinOp::Add, l(room), g(st.reason_len));
    let room = b.bin32(BinOp::Add, l(room), i32c(512));
    let reply = b.call_fn(runtime::ALLOC, vec![l(room), i32c(1)], &[ValTy::I32])[0];
    let r = b.set(ValTy::I32, Expr::Op(l(reply)));
    byte(&mut b, r, i32c(API_MAJOR as i32));
    byte(&mut b, r, i32c(API_MINOR as i32));
    let fine = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, g(st.faulted)));
    b.if_else(
        l(fine),
        |b| {
            byte(b, r, i32c(0)); // Ok
            let n = b.un(UnOp::ExtendU, ValTy::I32, l(writes));
            write_varint(b, r, l(n));
            let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(i), l(writes));
                b.emit(Inst::BrIf(l(done), 1));
                let w = row(b, g(st.writes), i, WRITE);
                add32(b, i, 1);
                for a in 0..3 {
                    let v = b.load(MemTy::I32, l(w), a * 4);
                    let v = b.un(UnOp::ExtendS, ValTy::I32, l(v));
                    write_zigzag(b, r, v);
                }
                for off in [12, 16] {
                    let v = b.load(MemTy::I32, l(w), off);
                    let v = b.un(UnOp::ExtendU, ValTy::I32, l(v));
                    write_varint(b, r, l(v));
                }
                b.emit(Inst::Br(0));
            });
            byte(b, r, i32c(0)); // more: none (an area call doesn't resume)
            let none = b.bin32(BinOp::Eq, l(places), i32c(0));
            b.if_else(
                l(none),
                |b| byte(b, r, i32c(0)),
                |b| placements(b, st, r, places),
            );
        },
        |b| {
            byte(b, r, i32c(1)); // Err
            write_fault(b, r, st, sites, &fault);
            byte(b, r, i32c(0)); // no extensions
        },
    );
    let len = b.bin32(BinOp::Sub, l(r), l(reply));
    b.ret(vec![i32c(1), l(reply), l(len)]);
    b.finish()
}

/// One byte at `w`.
fn byte(b: &mut FnBuilder, w: Local, v: Operand) {
    b.store(MemTy::U8, l(w), 0, v);
    advance(b, w, i32c(1));
}

/// One extension, `PLACEMENTS` (tag 7): the placements, laid out first to know their
/// length.
fn placements(b: &mut FnBuilder, st: State, r: Local, places: Local) {
    byte(b, r, i32c(1));
    write_varint(b, r, i64c(PLACEMENTS));
    let room = b.bin32(BinOp::Mul, l(places), i32c(PLACED_MAX));
    let room = b.bin32(BinOp::Add, l(room), i32c(8));
    let tmp = b.call_fn(runtime::ALLOC, vec![l(room), i32c(1)], &[ValTy::I32])[0];
    let t = b.set(ValTy::I32, Expr::Op(l(tmp)));
    let n = b.un(UnOp::ExtendU, ValTy::I32, l(places));
    write_varint(b, t, l(n));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(i), l(places));
        b.emit(Inst::BrIf(l(done), 1));
        let p = row(b, g(st.places), i, PLACED);
        add32(b, i, 1);
        let number = b.load(MemTy::I32, l(p), 0);
        let number = b.un(UnOp::ExtendU, ValTy::I32, l(number));
        write_varint(b, t, l(number));
        for a in 0..3 {
            let v = b.load(MemTy::I32, l(p), 4 + a * 4);
            let v = b.un(UnOp::ExtendS, ValTy::I32, l(v));
            write_zigzag(b, t, v);
        }
        let turns = b.load(MemTy::I32, l(p), 16);
        byte(b, t, l(turns));
        let index = b.load(MemTy::I32, l(p), 20);
        let index = b.un(UnOp::ExtendU, ValTy::I32, l(index));
        write_varint(b, t, l(index));
        b.emit(Inst::Br(0));
    });
    let len = b.bin32(BinOp::Sub, l(t), l(tmp));
    let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
    write_varint(b, r, l(len64));
    write_bytes(b, r, l(tmp), l(len));
}
