//! Finding things and calling them through a trait [T1, X3]: the calling side.
//!
//! Lowering leaves three kinds of entry for the host backend to provide
//! (`patina_ir::trait_entry`, `query_trait_entry`, `query_component_entry`):
//!
//! - **A query** asks the engine for the entities carrying a component, one
//!   component type at a time: in a region, nearest first (`entity.query-in`), or
//!   everywhere, in the order of their ids (`entity.all`, then their rows). For a
//!   trait the types are the ones the host says offer it (`calls.offers` of the
//!   trait's `#is`, [`crate::offers::is_id`]), and the lists are merged by
//!   distance, so a list of things is nearest first whoever offers.
//! - **A call through a trait** is one function for each function of a trait the
//!   mod calls, never one for each offerer. It is a switch, not a table: a thing
//!   whose component is one of the mod's own goes straight to that component's
//!   function, as any call on another entity does; any other goes to the host
//!   (`calls.call` with an `offer` target), which runs whichever mod offers. A
//!   call back into the mod through the host would need a second instance of it,
//!   which is why its own components never go that way.
//!
//! What the host refuses (the thing is gone, the offerer is struck out, the call
//! is too deep) fails the run at the call, with the engine's reason.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::flat;
use patina_ir::{BinOp, Callee, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};
use patina_sema::HostPrelude;

use crate::glue::Glue;
use crate::wire;

/// `position(handle) -> (x, y, z)`: where an entity is.
pub const POSITION: &str = "patina.host.position";
/// `near(component, within, x, y, z) -> (first row, rows)`: the entities carrying
/// a component in a sphere, nearest first, as the engine's rows.
pub const NEAR: &str = "patina.query.near";
/// `every(component) -> (first row, rows)`: every entity carrying a component, in
/// the order of their ids.
pub const EVERY: &str = "patina.query.every";
/// `run(types, k, item, has_region, within, x, y, z) -> (list, n)`: the entities
/// carrying each of `k` component types, as one list of `item`-byte items.
pub const RUN: &str = "patina.query.run";
/// `host_call(handle, component, method, args, len) -> (bytes, len)`: a call
/// through a trait that another mod answers.
pub const HOST_CALL: &str = "patina.trait.host_call";

/// The most things one query asks the engine for (its own cap for one call).
const MAX_FOUND: i32 = 4096;
/// A row's header: the entity's handle, its lasting id, which fields it carries.
const ROW_HEADER: i32 = 24;
/// A row's pose, when it carries one: its space, its place, where it faces.
const ROW_POSE: i32 = 40;

fn f64c(x: f64) -> Operand {
    Operand::F64(x.to_bits())
}

impl Glue<'_> {
    fn entity_if(&self) -> String {
        format!("manifold:entity/entity@{}", self.resolved.version)
    }

    fn calls_if(&self) -> String {
        format!("manifold:interop/calls@{}", self.resolved.version)
    }

    /// Where the rows start in the engine's packed rows at `rows`, and how many
    /// there are: a count, a count of spaces and the spaces come first.
    fn rows_of(b: &mut FnBuilder, rows: Local) -> (Local, Local) {
        let count = b.load(MemTy::I32, l(rows), 0);
        let spaces = b.load(MemTy::I32, l(rows), 4);
        let table = b.bin32(BinOp::Mul, l(spaces), i32c(16));
        let first = b.bin32(BinOp::Add, l(rows), i32c(8));
        let first = b.bin32(BinOp::Add, l(first), l(table));
        (first, count)
    }

    /// [`POSITION`]: the entity's row, read for its pose.
    pub fn position_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_if();
        let (read, sig) = self.import(m, &iface, "read-entities")?;
        let ret = self.types.result_of(&iface, "read-entities")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let gone = "the entity is gone, so it has no position";
        let (gp, gl) = (m.data(gone.as_bytes().to_vec()), gone.len() as i32);
        let mut b = FnBuilder::new(
            POSITION,
            vec![ValTy::I64],
            vec![ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let handles = Self::alloc(&mut b, 8, 8);
        b.store(MemTy::I64, l(handles), 0, l(b.param(0)));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        // fields: pose (bit 0).
        let args = vec![l(handles), i32c(8), i32c(1), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the entity's position was not read")?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let (first, count) = Self::rows_of(&mut b, rows);
        let present = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(count), |b| {
            let fields = b.load(MemTy::I32, l(first), 16);
            b.assign(
                present,
                Expr::Bin(BinOp::And, ValTy::I32, l(fields), i32c(1)),
            );
        });
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
        b.if_(l(absent), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(gp), i32c(gl)],
                &[],
            );
        });
        let x = b.load(MemTy::F64, l(first), 32);
        let y = b.load(MemTy::F64, l(first), 40);
        let z = b.load(MemTy::F64, l(first), 48);
        b.ret(vec![l(x), l(y), l(z)]);
        Ok(b.finish())
    }

    /// [`NEAR`]: `entity.query-in` over a sphere, for the entities carrying one
    /// component (players' bodies too), with their poses, nearest first. Its
    /// arguments are more than the canonical ABI passes as values, so they go in
    /// memory, laid out as the function's parameters are.
    pub fn query_near_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_if();
        let (query, sig) = self.import(m, &iface, "query-in")?;
        if !sig.indirect_params || sig.params != [ValTy::I32, ValTy::I32] {
            return Err(
                "entity.query-in no longer takes its arguments in memory: update the Manifold backend"
                    .into(),
            );
        }
        let ret = self.types.result_of(&iface, "query-in")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let param = |name: &str| self.types.param_of(&iface, "query-in", name);
        let (space, shape, filter, fields, order, max) = (
            param("space")?,
            param("shape")?,
            param("filter")?,
            param("fields")?,
            param("order")?,
            param("max")?,
        );
        let at = self
            .types
            .layouts
            .offsets([&space, &shape, &filter, &fields, &order, &max]);
        let size = (at[5] + self.types.size(&max)).next_multiple_of(8);
        let sphere = self.types.case(&shape, "sphere")?;
        let shape_at = at[1] + self.types.variant_payload(&shape)?;
        let (with_at, _) = self.types.field(&filter, "with")?;
        let (players_at, _) = self.types.field(&filter, "include-players")?;
        let nearest = self.types.case(&order, "nearest")?;

        let mut b = FnBuilder::new(
            NEAR,
            vec![ValTy::I64, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64],
            vec![ValTy::I32, ValTy::I32],
        );
        let (component, within) = (b.param(0), b.param(1));
        let centre = [b.param(2), b.param(3), b.param(4)];
        let args = Self::alloc(&mut b, size, 8);
        // Everything not said is nothing: no archetypes, no owner, no tags.
        for word in 0..size / 8 {
            b.store(MemTy::I64, l(args), 8 * word, i64c(0));
        }
        // shape: sphere(centre, radius).
        b.store(MemTy::U8, l(args), at[1], i32c(sphere as i32));
        for (k, c) in centre.iter().enumerate() {
            b.store(MemTy::F64, l(args), shape_at + 8 * k as u32, l(*c));
        }
        let radius = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(within));
        b.store(MemTy::I32, l(args), shape_at + 24, l(radius));
        // filter: carrying the component, players' bodies among them.
        let with = Self::alloc(&mut b, 8, 8);
        b.store(MemTy::I64, l(with), 0, l(component));
        b.store(MemTy::I32, l(args), at[2] + with_at, l(with));
        b.store(MemTy::I32, l(args), at[2] + with_at + 4, i32c(1));
        b.store(MemTy::U8, l(args), at[2] + players_at, i32c(1));
        // fields: pose (bit 0); nearest first; as many as the engine gives.
        b.store(MemTy::U8, l(args), at[3], i32c(1));
        b.store(MemTy::U8, l(args), at[4], i32c(nearest as i32));
        b.store(MemTy::I32, l(args), at[5], i32c(MAX_FOUND));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        b.emit(Inst::Call {
            callee: query,
            args: vec![l(args), l(rp)],
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the world was not searched")?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let (first, count) = Self::rows_of(&mut b, rows);
        b.ret(vec![l(first), l(count)]);
        Ok(b.finish())
    }

    /// [`EVERY`]: `entity.all` for the entities carrying one component, then
    /// their rows (`entity.read-entities`), which hold each one's lasting id.
    pub fn query_every_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_if();
        let (all, all_sig) = self.import(m, &iface, "all")?;
        let all_ret = self.types.result_of(&iface, "all")?;
        let (apo, _, _) = self.types.result_payload(&all_ret)?;
        let (read, read_sig) = self.import(m, &iface, "read-entities")?;
        let read_ret = self.types.result_of(&iface, "read-entities")?;
        let (rpo, _, _) = self.types.result_payload(&read_ret)?;
        let mut b = FnBuilder::new(EVERY, vec![ValTy::I64], vec![ValTy::I32, ValTy::I32]);
        let carrying = Self::alloc(&mut b, 8, 8);
        b.store(MemTy::I64, l(carrying), 0, l(b.param(0)));
        let rp = Self::alloc(&mut b, self.types.size(&all_ret).max(16), 8);
        // space: none (every space); carrying: the one component.
        let args = vec![
            i32c(0),
            i64c(0),
            i64c(0),
            l(carrying),
            i32c(1),
            i32c(MAX_FOUND),
            l(rp),
        ];
        self.checked_read(&all_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: all,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &all_ret, rp, "the world was not searched")?;
        let handles = b.load(MemTy::I32, l(rp), apo);
        let bytes = b.load(MemTy::I32, l(rp), apo + 4);
        let rd = Self::alloc(&mut b, self.types.size(&read_ret).max(16), 8);
        // fields: none; a row's header is the entity and its lasting id.
        let args = vec![l(handles), l(bytes), i32c(0), l(rd)];
        self.checked_read(&read_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &read_ret, rd, "the world was not searched")?;
        let rows = b.load(MemTy::I32, l(rd), rpo);
        let (first, count) = Self::rows_of(&mut b, rows);
        b.ret(vec![l(first), l(count)]);
        Ok(b.finish())
    }

    /// [`RUN`]: one list from the entities carrying each of `k` component types.
    /// With a region each type's rows come nearest first and the lists are merged
    /// by distance; without, the types go in order (their ids', ascending) and
    /// each type's entities in the order of their ids. An item is the entity's
    /// handle and lasting id, and for a 24-byte item the component's type id.
    pub fn query_run_fn() -> Function {
        let mut b = FnBuilder::new(
            RUN,
            vec![
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let (types, k, item, has_region) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let within = b.param(4);
        let centre = [b.param(5), b.param(6), b.param(7)];
        // Each type's rows still to take: where the next one is, and how many.
        let heads_bytes = b.bin32(BinOp::Mul, l(k), i32c(8));
        let heads_room = b.bin32(BinOp::Add, l(heads_bytes), i32c(8));
        let heads = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(heads_room), i32c(8)],
            &[ValTy::I32],
        )[0];
        let total = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(k));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(i), i32c(8));
            let type_at = b.bin32(BinOp::Add, l(types), l(off));
            let component = b.load(MemTy::I64, l(type_at), 0);
            let (first, count) = (b.local(ValTy::I32), b.local(ValTy::I32));
            b.if_else(
                l(has_region),
                |b| {
                    let r = b.call_fn(
                        NEAR,
                        vec![
                            l(component),
                            l(within),
                            l(centre[0]),
                            l(centre[1]),
                            l(centre[2]),
                        ],
                        &[ValTy::I32, ValTy::I32],
                    );
                    b.assign(first, Expr::Op(l(r[0])));
                    b.assign(count, Expr::Op(l(r[1])));
                },
                |b| {
                    let r = b.call_fn(EVERY, vec![l(component)], &[ValTy::I32, ValTy::I32]);
                    b.assign(first, Expr::Op(l(r[0])));
                    b.assign(count, Expr::Op(l(r[1])));
                },
            );
            let head = b.bin32(BinOp::Add, l(heads), l(off));
            b.store(MemTy::I32, l(head), 0, l(first));
            b.store(MemTy::I32, l(head), 4, l(count));
            b.assign(total, Expr::Bin(BinOp::Add, ValTy::I32, l(total), l(count)));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let room = b.bin32(BinOp::Mul, l(total), l(item));
        let room = b.bin32(BinOp::Add, l(room), i32c(8));
        let out = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(8)],
            &[ValTy::I32],
        )[0];
        let q = b.set(ValTy::I32, Expr::Op(l(out)));
        let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            // The type whose next row is nearest (the first with any, when there
            // is no region: every distance is then nothing).
            let best = b.set(ValTy::I32, Expr::Op(i32c(-1)));
            let best_d = b.set(ValTy::F64, Expr::Op(f64c(0.0)));
            let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(j), l(k));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Mul, l(j), i32c(8));
                let head = b.bin32(BinOp::Add, l(heads), l(off));
                let left = b.load(MemTy::I32, l(head), 4);
                b.if_(l(left), |b| {
                    let row = b.load(MemTy::I32, l(head), 0);
                    let d = b.set(ValTy::F64, Expr::Op(f64c(0.0)));
                    b.if_(l(has_region), |b| {
                        for (axis, c) in centre.iter().enumerate() {
                            let p = b.load(MemTy::F64, l(row), 32 + 8 * axis as u32);
                            let diff =
                                b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(p), l(*c)));
                            let sq = b.set(
                                ValTy::F64,
                                Expr::Bin(BinOp::Mul, ValTy::F64, l(diff), l(diff)),
                            );
                            b.assign(d, Expr::Bin(BinOp::Add, ValTy::F64, l(d), l(sq)));
                        }
                    });
                    let none = b.bin32(BinOp::LtS, l(best), i32c(0));
                    let nearer = b.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::LtS, ValTy::F64, l(d), l(best_d)),
                    );
                    let take = b.bin32(BinOp::Or, l(none), l(nearer));
                    b.if_(l(take), |b| {
                        b.assign(best, Expr::Op(l(j)));
                        b.assign(best_d, Expr::Op(l(d)));
                    });
                });
                b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                b.emit(Inst::Br(0));
            });
            let none = b.bin32(BinOp::LtS, l(best), i32c(0));
            b.emit(Inst::BrIf(l(none), 1));
            let off = b.bin32(BinOp::Mul, l(best), i32c(8));
            let head = b.bin32(BinOp::Add, l(heads), l(off));
            let row = b.load(MemTy::I32, l(head), 0);
            let handle = b.load(MemTy::I64, l(row), 0);
            let id = b.load(MemTy::I64, l(row), 8);
            b.store(MemTy::I64, l(q), 0, l(handle));
            b.store(MemTy::I64, l(q), 8, l(id));
            let thing = b.bin32(BinOp::Eq, l(item), i32c(patina_ir::THING_BYTES as i32));
            b.if_(l(thing), |b| {
                let type_at = b.bin32(BinOp::Add, l(types), l(off));
                let component = b.load(MemTy::I64, l(type_at), 0);
                b.store(MemTy::I64, l(q), 16, l(component));
            });
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(item)));
            b.assign(n, Expr::Bin(BinOp::Add, ValTy::I32, l(n), i32c(1)));
            // On to the type's next row: a row is its header, and its pose when it
            // carries one.
            let fields = b.load(MemTy::I32, l(row), 16);
            let pose = b.bin32(BinOp::And, l(fields), i32c(1));
            let pose = b.bin32(BinOp::Mul, l(pose), i32c(ROW_POSE));
            let stride = b.bin32(BinOp::Add, l(pose), i32c(ROW_HEADER));
            let next = b.bin32(BinOp::Add, l(row), l(stride));
            b.store(MemTy::I32, l(head), 0, l(next));
            let left = b.load(MemTy::I32, l(head), 4);
            let left = b.bin32(BinOp::Sub, l(left), i32c(1));
            b.store(MemTy::I32, l(head), 4, l(left));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out), l(n)]);
        b.finish()
    }

    /// `patina.query.trait.<Trait>(has_region, within, x, y, z) -> (list, n)`:
    /// the things that offer the trait in the shape this mod was built against
    /// (`is`, the trait's `#is` id): the host says which component types do.
    pub fn query_trait_fn(&self, m: &mut Module, name: &str, is: u64) -> Result<Function, String> {
        let iface = self.calls_if();
        let (offers, sig) = self.import(m, &iface, "offers")?;
        let mut b = FnBuilder::new(
            patina_ir::query_trait_entry(name),
            vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64],
            vec![ValTy::I32, ValTy::I32],
        );
        // A list of type ids: where it is, and how many.
        let rp = Self::alloc(&mut b, 8, 4);
        let args = vec![i64c(is as i64), l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: offers,
            args,
            results: vec![],
        });
        let types = b.load(MemTy::I32, l(rp), 0);
        let k = b.load(MemTy::I32, l(rp), 4);
        let r = b.call_fn(
            RUN,
            vec![
                l(types),
                l(k),
                i32c(patina_ir::THING_BYTES as i32),
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
            ],
            &[ValTy::I32, ValTy::I32],
        );
        b.ret(vec![l(r[0]), l(r[1])]);
        Ok(b.finish())
    }

    /// The same for a trait only this mod can name: the component types that
    /// offer it are the mod's own, known here.
    pub fn query_own_trait_fn(name: &str, own: &[u64]) -> Function {
        let mut b = FnBuilder::new(
            patina_ir::query_trait_entry(name),
            vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64],
            vec![ValTy::I32, ValTy::I32],
        );
        let types = Self::alloc(&mut b, 8 * own.len().max(1) as u32, 8);
        for (k, id) in own.iter().enumerate() {
            b.store(MemTy::I64, l(types), 8 * k as u32, i64c(*id as i64));
        }
        let r = b.call_fn(
            RUN,
            vec![
                l(types),
                i32c(own.len() as i32),
                i32c(patina_ir::THING_BYTES as i32),
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
            ],
            &[ValTy::I32, ValTy::I32],
        );
        b.ret(vec![l(r[0]), l(r[1])]);
        b.finish()
    }

    /// `patina.query.component.<Component>(…) -> (list, n)`: the entities
    /// carrying a component of the mod, by its type id.
    pub fn query_component_fn(name: &str, component: u64) -> Function {
        let mut b = FnBuilder::new(
            patina_ir::query_component_entry(name),
            vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64],
            vec![ValTy::I32, ValTy::I32],
        );
        let types = Self::alloc(&mut b, 8, 8);
        b.store(MemTy::I64, l(types), 0, i64c(component as i64));
        let r = b.call_fn(
            RUN,
            vec![
                l(types),
                i32c(1),
                i32c(patina_ir::ENTITY_BYTES as i32),
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
            ],
            &[ValTy::I32, ValTy::I32],
        );
        b.ret(vec![l(r[0]), l(r[1])]);
        b.finish()
    }

    /// [`HOST_CALL`]: `calls.call` on an `offer` target: the host runs the function
    /// the thing's component's mod offers for `method`, inside this run. What it
    /// refuses fails the run here, with its reason.
    pub fn trait_host_call_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.calls_if();
        let (call, sig) = self.import(m, &iface, "call")?;
        let ret = self.types.result_of(&iface, "call")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let target = self.types.param_of(&iface, "call", "target")?;
        let offer = self.types.case(&target, "offer")?;
        let mut b = FnBuilder::new(
            HOST_CALL,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            i32c(offer as i32),
            l(b.param(0)),
            l(b.param(1)),
            l(b.param(2)),
            l(b.param(3)),
            l(b.param(4)),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "a call through a trait",
            &[],
            &[
                ("missing", "the thing is gone, or no longer offers it"),
                ("unavailable", "it can't be called"),
            ],
        )?;
        let bytes = b.load(MemTy::I32, l(rp), po);
        let len = b.load(MemTy::I32, l(rp), po + 4);
        b.ret(vec![l(bytes), l(len)]);
        Ok(b.finish())
    }

    /// `patina.trait.<Trait>.<fn>(handle, id, component, params…) -> results`:
    /// function `method` of trait `t`, on a thing. `own` are the mod's own
    /// components that offer the trait, each by its type id and the entry that
    /// calls its function on another entity (`patina.remote.…`). `method_id` is
    /// the function's id for a trait other mods can offer; a trait only this mod
    /// can name has none, and a thing of it is always one of `own`.
    pub fn trait_thunk(
        &self,
        m: &mut Module,
        prelude: &HostPrelude,
        t: u16,
        method: usize,
        own: &[(u64, String)],
        method_id: Option<u64>,
    ) -> Function {
        let tr = &prelude.traits[t as usize];
        let tf = &tr.fns[method];
        let name = format!("{}.{}", tr.name, tf.name);
        let mut params = vec![ValTy::I64, ValTy::I64, ValTy::I64];
        let mut args: Vec<(patina_sema::Ty, usize)> = Vec::new();
        for (_, ty) in &tf.params {
            args.push((*ty, params.len()));
            params.extend(flat(*ty));
        }
        let results = flat(tf.ret);
        let mut b = FnBuilder::new(
            patina_ir::trait_entry(&name),
            params.clone(),
            results.clone(),
        );
        let (handle, id, component) = (b.param(0), b.param(1), b.param(2));
        // One of the mod's own: straight to its function.
        for (type_id, entry) in own {
            let is = b.bin64(BinOp::Eq, l(component), i64c(*type_id as i64));
            b.if_(l(is), |b| {
                let mut call_args = vec![l(handle), l(id)];
                call_args.extend((3..params.len()).map(|i| l(b.param(i))));
                let r = b.call_fn(entry, call_args, &results);
                b.ret(r.into_iter().map(l).collect());
            });
        }
        let Some(method_id) = method_id else {
            let why = format!("nothing in this mod offers `{}` for this thing", tr.name);
            let (wp, wl) = (m.data(why.as_bytes().to_vec()), why.len() as i32);
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(wp), i32c(wl)],
                &[],
            );
            b.emit(Inst::Trap);
            return b.finish();
        };
        // Another mod's: the arguments as bytes, through the host, and what it
        // gives back read from bytes.
        let locals: Vec<Local> = (3..params.len()).map(|i| b.param(i)).collect();
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for (ty, _) in &args {
            fixed += wire::room(*ty, &locals, &mut k, &mut texts);
        }
        let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
        for text in texts {
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(text)));
        }
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        let mut k = 0;
        for (ty, _) in &args {
            wire::encode(&mut b, *ty, &locals, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let r = b.call_fn(
            HOST_CALL,
            vec![
                l(handle),
                l(component),
                i64c(method_id as i64),
                l(buf),
                l(len),
            ],
            &[ValTy::I32, ValTy::I32],
        );
        let p = b.set(ValTy::I32, Expr::Op(l(r[0])));
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        wire::decode(&mut b, tf.ret, &outs, &mut 0, p);
        b.ret(outs.into_iter().map(l).collect());
        b.finish()
    }
}

/// Whether any function of the module calls `name`.
pub fn calls(m: &Module, name: &str) -> bool {
    let mut found = false;
    for f in &m.functions {
        crate::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: patina_ir::Callee::Func(n),
                ..
            } = i
                && n == name
            {
                found = true;
            }
        });
    }
    found
}

/// A remote entry's guard (`patina_ir::remote_guard`): `(own handle, target's
/// handle) -> bool`. A callee that `stays` on its own entity needs the caller's
/// frames in the host only when it is called on the caller's own entity.
pub fn remote_guard_fn(name: &str, stays: bool) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I64, ValTy::I64], vec![ValTy::I32]);
    let needed = if stays {
        b.bin64(BinOp::Eq, l(b.param(0)), l(b.param(1)))
    } else {
        b.set(ValTy::I32, Expr::Op(i32c(1)))
    };
    b.ret(vec![l(needed)]);
    b.finish()
}

/// A trait function's guard (`patina_ir::trait_guard`): `(own handle, thing's
/// handle, thing's component) -> bool`. `stays` are the mod's own offering
/// components whose function stays on its entity; a thing of any other component
/// (another mod's among them) may come back to the caller.
pub fn trait_guard_fn(name: &str, stays: &[u64]) -> Function {
    let mut b = FnBuilder::new(
        name,
        vec![ValTy::I64, ValTy::I64, ValTy::I64],
        vec![ValTy::I32],
    );
    let (own, handle, component) = (b.param(0), b.param(1), b.param(2));
    for id in stays {
        let is = b.bin64(BinOp::Eq, l(component), i64c(*id as i64));
        b.if_(l(is), |b| {
            let same = b.bin64(BinOp::Eq, l(own), l(handle));
            b.ret(vec![l(same)]);
        });
    }
    b.ret(vec![i32c(1)]);
    b.finish()
}

/// Every function of the module's bodies named `<prefix><rest>`: each `rest`, once.
pub fn called_with_prefix(m: &Module, prefix: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for f in &m.functions {
        crate::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
                && let Some(rest) = name.strip_prefix(prefix)
                && !found.iter().any(|x| x == rest)
            {
                found.push(rest.to_string());
            }
        });
    }
    found
}
