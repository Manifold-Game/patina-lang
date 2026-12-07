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

use crate::glue::{Glue, fill};
use patina_link::wire;

/// `position(handle) -> (x, y, z)`: where an entity is.
pub const POSITION: &str = "patina.host.position";
/// `world_place(entity: i64, x, y, z: f64) -> (f64, f64, f64)`: a place in the
/// entity's frame, in its world [A2; r8/lang].
pub const WORLD_PLACE: &str = "patina.host.world_place";
/// `owner(handle) -> Player?`: the player an entity belongs to (whether there is
/// one, then the player's five values).
pub const OWNER: &str = "patina.host.entity.owner";
/// `find(components, first, second, has_region, within, x, y, z) -> (list, n)`:
/// every (entity, offering component) the host finds, as a list of things. With
/// `components` the two values are where a list of component type ids is and how
/// many it holds; without, a trait's id and its shape's.
pub const FIND: &str = "patina.query.find";
/// `host_call(handle, component, method, args, len) -> (bytes, len)`: a call
/// through a trait that another mod answers.
pub const HOST_CALL: &str = "patina.trait.host_call";
/// [`HOST_CALL`] for a trait's function that can fail: a `failed` answer is the
/// callee's error's bytes, its length marked with [`crate::xcalls::FAILED_BIT`]
/// [crossmod-1]. Only a mod that calls one has it.
pub const HOST_CALL_FAILING: &str = "patina.trait.host_call_failing";
/// `near(trait, shape, within, x, y, z) -> (list, n)`: every entity and block
/// cell offering a trait in a sphere, nearest first, as a list of things [E7].
pub const NEAR: &str = "patina.query.near";

/// How a search for a trait finds blocks [E7].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// It doesn't: the entity search ([`FIND`]) alone.
    No,
    /// In a region it does ([`NEAR`]), and the mod's code searches for the
    /// trait only in regions: the entry is that search alone.
    Region,
    /// In a region it does; everywhere, the entity search.
    RegionAndEverywhere,
}

/// The engine's cap on the things one search answers.
const MAX_FOUND: i32 = 4096;
impl Glue<'_> {
    /// How many things a search asks the engine for. On an engine that refuses a
    /// search past its cap (`tick_limit_refused`, final list D01), one more than
    /// the cap: a search that matches more is refused `too-large(4096)` and fails
    /// at its line, never cut short. A caller's own `max` is no cut to the engine,
    /// so asking for the cap itself answered the first 4,096 and said nothing.
    /// Before that engine, the cap (its answer then was cut at it either way).
    fn search_max(&self) -> i32 {
        if self.resolved.tick_limit_refused {
            MAX_FOUND + 1
        } else {
            MAX_FOUND
        }
    }

    /// What the engine's `too-large` means at a search ([`Self::search_max`]): on an
    /// engine that says a tick's limits as `tick-limit`, the search's own limits.
    fn search_too_large(&self) -> &'static str {
        if self.resolved.tick_limit_refused {
            Self::TOO_MANY_OR_WIDE
        } else {
            Self::TOO_MUCH_OR_WIDE
        }
    }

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
        let mut b = FnBuilder::new(
            POSITION,
            vec![ValTy::I64],
            vec![ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let first = self.pose_row(&mut b, m)?;
        let x = b.load(MemTy::F64, l(first), 32);
        let y = b.load(MemTy::F64, l(first), 40);
        let z = b.load(MemTy::F64, l(first), 48);
        b.ret(vec![l(x), l(y), l(z)]);
        Ok(b.finish())
    }

    /// [`WORLD_PLACE`]: the entity's row, read for its pose; the place written in
    /// the entity's frame (x east, y up, z south as it was placed) turned about
    /// the up axis by its yaw, as the engine turns it (`Quat::from_rotation_y`: a
    /// positive yaw turns left), and moved to its feet [A2; r8/lang]. The sine and
    /// cosine are the language's own, the engine's bits on every host [P7].
    pub fn world_place_fn(&self, m: &mut Module) -> Result<Function, String> {
        use patina_ir::maths::{COS, SIN};
        let mut b = FnBuilder::new(
            WORLD_PLACE,
            vec![ValTy::I64, ValTy::F64, ValTy::F64, ValTy::F64],
            vec![ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let (ox, oy, oz) = (b.param(1), b.param(2), b.param(3));
        let first = self.pose_row(&mut b, m)?;
        let x = b.load(MemTy::F64, l(first), 32);
        let y = b.load(MemTy::F64, l(first), 40);
        let z = b.load(MemTy::F64, l(first), 48);
        // The yaw is an `f32` in radians, read as its bits.
        let yaw = b.load(MemTy::I32, l(first), 56);
        let yaw = b.un(UnOp::F32BitsToF64, ValTy::I32, l(yaw));
        let s = b.call_fn(SIN, vec![l(yaw)], &[ValTy::F64])[0];
        let c = b.call_fn(COS, vec![l(yaw)], &[ValTy::F64])[0];
        // x' = x·cos + z·sin, z' = z·cos − x·sin.
        let xc = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(ox), l(c)));
        let zs = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(oz), l(s)));
        let tx = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(xc), l(zs)));
        let zc = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(oz), l(c)));
        let xs = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(ox), l(s)));
        let tz = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(zc), l(xs)));
        let wx = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(x), l(tx)));
        let wy = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(y), l(oy)));
        let wz = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(z), l(tz)));
        b.ret(vec![l(wx), l(wy), l(wz)]);
        Ok(b.finish())
    }

    /// The first parameter's entity's row, read for its pose: where the row is. A
    /// gone entity fails the run.
    fn pose_row(&self, b: &mut FnBuilder, m: &mut Module) -> Result<Local, String> {
        let iface = self.entity_if();
        let (read, sig) = self.import(m, &iface, "read-entities")?;
        let ret = self.types.result_of(&iface, "read-entities")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let gone = "the entity is gone, so it has no position";
        let (gp, gl) = (m.data(gone.as_bytes().to_vec()), gone.len() as i32);
        let handles = Self::alloc(b, 8, 8);
        b.store(MemTy::I64, l(handles), 0, l(b.param(0)));
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        // fields: pose (bit 0).
        let args = vec![l(handles), i32c(8), i32c(1), l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        // (In a timer's code, one of the tick's limits stops the timers.)
        let zero = Operand::F64(0f64.to_bits());
        self.tick_limit(b, m, &ret, rp, None, vec![zero.clone(), zero.clone(), zero])?;
        self.refuse_saying(
            b,
            m,
            &ret,
            rp,
            "the entity's position was not read",
            &[],
            &[("too-large", Self::TOO_MUCH)],
        )?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let (first, count) = Self::rows_of(b, rows);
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
        Ok(first)
    }

    /// [`OWNER`]: the entity's row, read for its owner alone (so a row with nothing
    /// else in it, and a mod that never asks has no code for it). The engine's
    /// owner of an entity is the world, a mod, or a player: only a player is a
    /// value a script can hold, so the other two, and an entity that is gone, are
    /// `none`. The player is found as a paused call's kept player is, by their id:
    /// where they are connected and their body, or neither when they are away.
    pub fn owner_fn(&self, m: &mut Module) -> Result<Function, String> {
        use patina_ir::lower::task_rt;
        /// `row-fields.owner`, and the engine's kind of owner that is a player.
        const OWNER_FIELD: i32 = 1 << 3;
        const A_PLAYER: i32 = 1;
        let iface = self.entity_if();
        let (read, sig) = self.import(m, &iface, "read-entities")?;
        let ret = self.types.result_of(&iface, "read-entities")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let mut b = FnBuilder::new(
            OWNER,
            vec![ValTy::I64],
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
            ],
        );
        let nobody = vec![i32c(0), i64c(0), i64c(0), i64c(0), i64c(0), i64c(0)];
        let handles = Self::alloc(&mut b, 8, 8);
        b.store(MemTy::I64, l(handles), 0, l(b.param(0)));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handles), i32c(8), i32c(OWNER_FIELD), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        self.tick_limit(&mut b, m, &ret, rp, None, nobody.clone())?;
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the entity's owner was not read",
            &[],
            &[("too-large", Self::TOO_MUCH)],
        )?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let (first, count) = Self::rows_of(&mut b, rows);
        // No row (the entity is gone), no owner in it, or an owner that is no
        // player: nobody.
        let none = b.un(UnOp::Eqz, ValTy::I32, l(count));
        b.if_(l(none), |b| b.ret(nobody.clone()));
        let fields = b.load(MemTy::I32, l(first), 16);
        let has = b.bin32(BinOp::And, l(fields), i32c(OWNER_FIELD));
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(nobody.clone()));
        // The owner is the row's one field, after its 24-byte header: the kind,
        // a mod's place in the mod table, and a player's sixteen bytes.
        let kind = b.load(MemTy::I32, l(first), 24);
        let other = b.bin32(BinOp::Ne, l(kind), i32c(A_PLAYER));
        b.if_(l(other), |b| b.ret(nobody.clone()));
        // The id's two halves, each most significant byte first.
        let mut halves = Vec::new();
        for at in [32u32, 40] {
            let half = b.set(ValTy::I64, Expr::Op(i64c(0)));
            for k in 0..8u32 {
                let byte = b.load(MemTy::U8, l(first), at + k);
                let wide = b.un(UnOp::ExtendU, ValTy::I32, l(byte));
                let up = b.bin64(BinOp::Shl, l(half), i64c(8));
                b.assign(half, Expr::Bin(BinOp::Or, ValTy::I64, l(up), l(wide)));
            }
            halves.push(half);
        }
        let (high, low) = (halves[0], halves[1]);
        let now = b.call_fn(
            task_rt::PLAYER_AGAIN,
            vec![l(high), l(low)],
            &[ValTy::I64, ValTy::I64, ValTy::I64],
        );
        b.ret(vec![
            i32c(1),
            l(now[0]),
            l(high),
            l(low),
            l(now[1]),
            l(now[2]),
        ]);
        Ok(b.finish())
    }

    /// [`FIND`]: `entity.offering`, the host's one search for every (entity,
    /// offering component): by a trait and its shape (what the mods' declarations
    /// say offers it) or by component types the caller gives. With a region the
    /// rows come nearest first, players' bodies among them; without, every carrier
    /// in the order of their ids. A row is a thing as a list holds one, so the
    /// host's answer is the list. Its arguments are more than the canonical ABI
    /// passes as values, so they go in memory, laid out as the function's
    /// parameters are.
    pub fn query_find_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_if();
        let (find, sig) = self.import(m, &iface, "offering")?;
        if !sig.indirect_params || sig.params != [ValTy::I32, ValTy::I32] {
            return Err(
                "entity.offering no longer takes its arguments in memory: update the Manifold backend"
                    .into(),
            );
        }
        let ret = self.types.result_of(&iface, "offering")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let param = |name: &str| self.types.param_of(&iface, "offering", name);
        let (which, space, shape, filter, max) = (
            param("which")?,
            param("space")?,
            param("shape")?,
            param("filter")?,
            param("max")?,
        );
        let at = self
            .types
            .layouts
            .offsets([&which, &space, &shape, &filter, &max]);
        let size = (at[4] + self.types.size(&max)).next_multiple_of(8);
        let by_trait = self.types.case(&which, "trait-shape")?;
        let by_components = self.types.case(&which, "components")?;
        let which_at = at[0] + self.types.variant_payload(&which)?;
        let (shape_some, a_shape) = self.types.option_payload(&shape)?;
        let (space_some, _) = self.types.option_payload(&space)?;
        let sphere = self.types.case(&a_shape, "sphere")?;
        let sphere_at = at[2] + shape_some + self.types.variant_payload(&a_shape)?;
        let (players_at, _) = self.types.field(&filter, "include-players")?;

        let mut b = FnBuilder::new(
            FIND,
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let (components, first, second) = (b.param(0), b.param(1), b.param(2));
        let (has_region, within) = (b.param(3), b.param(4));
        let centre = [b.param(5), b.param(6), b.param(7)];
        let args = Self::alloc(&mut b, size, 8);
        // Everything not said is nothing: no space, no shape, an empty filter.
        b.emit(Inst::Zero {
            dst: l(args),
            len: i32c(size as i32),
        });
        b.if_else(
            l(components),
            |b| {
                // components(list): where the type ids are, and how many.
                b.store(MemTy::U8, l(args), at[0], i32c(by_components as i32));
                let ptr = b.un(UnOp::Wrap, ValTy::I64, l(first));
                let len = b.un(UnOp::Wrap, ValTy::I64, l(second));
                b.store(MemTy::I32, l(args), which_at, l(ptr));
                b.store(MemTy::I32, l(args), which_at + 4, l(len));
            },
            |b| {
                // trait-shape((trait, shape)).
                b.store(MemTy::U8, l(args), at[0], i32c(by_trait as i32));
                b.store(MemTy::I64, l(args), which_at, l(first));
                b.store(MemTy::I64, l(args), which_at + 8, l(second));
            },
        );
        // A region is in the world the code's entity is in [O8; reach].
        let (space_hi, space_lo) = self.run_space(m, &mut b);
        b.if_(l(has_region), |b| {
            // space: some(the run's world); shape: some(sphere(centre, radius)).
            b.store(MemTy::U8, l(args), at[1], i32c(1));
            b.store(MemTy::I64, l(args), at[1] + space_some, l(space_hi));
            b.store(MemTy::I64, l(args), at[1] + space_some + 8, l(space_lo));
            b.store(MemTy::U8, l(args), at[2], i32c(1));
            b.store(MemTy::U8, l(args), at[2] + shape_some, i32c(sphere as i32));
            for (k, c) in centre.iter().enumerate() {
                b.store(MemTy::F64, l(args), sphere_at + 8 * k as u32, l(*c));
            }
            let radius = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(within));
            b.store(MemTy::I32, l(args), sphere_at + 24, l(radius));
            // Players' bodies among them, as everywhere-searches have them.
            b.store(MemTy::U8, l(args), at[3] + players_at, i32c(1));
        });
        b.store(MemTy::I32, l(args), at[4], i32c(self.search_max()));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        b.emit(Inst::Call {
            callee: find,
            args: vec![l(args), l(rp)],
            results: vec![],
        });
        self.tick_limit(
            &mut b,
            m,
            &ret,
            rp,
            Some((l(has_region), l(within))),
            vec![i32c(0), i32c(0)],
        )?;
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the world was not searched",
            &[],
            &[("too-large", self.search_too_large())],
        )?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        b.ret(vec![l(rows), l(n)]);
        Ok(b.finish())
    }

    /// [`NEAR`]: `entity.offering-near` by a trait and its shape, in a sphere in this
    /// world: every entity and every block cell whose type offers it, through this
    /// tick's edits, nearest first [E7]. Each is a thing as a list holds one: its
    /// handle, which lasts the tick, then 0 for the lasting id and for the
    /// component, so a call through the trait goes to the host by the handle
    /// (`calls.call-on`, [`HOST_CALL`]) and never branches on what was found.
    pub fn query_near_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_if();
        let (near, sig) = self.import(m, &iface, "offering-near")?;
        if !sig.indirect_params || sig.params != [ValTy::I32, ValTy::I32] {
            return Err(
                "entity.offering-near no longer takes its arguments in memory: update the Manifold backend"
                    .into(),
            );
        }
        let ret = self.types.result_of(&iface, "offering-near")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let found = self
            .types
            .list_element(&ok.ok_or("offering-near gives no list")?)?;
        let stride = self.types.size(&found);
        let (handle_at, _) = self.types.field(&found, "handle")?;
        let wide = patina_ir::lower::wide_things();
        // A wide thing's offer and lasting form: `cell` is a world (two halves)
        // then a place (three `s32`s at 16, 20 and 24).
        let lasting = if wide {
            let (offer_at, _) = self.types.field(&found, "offer")?;
            let (lasting_at, lasting) = self.types.field(&found, "lasting")?;
            let payload = self.types.variant_payload(&lasting)?;
            let cell = self.types.case(&lasting, "cell")?;
            Some((offer_at, lasting_at, lasting_at + payload, cell))
        } else {
            None
        };
        let item = if wide {
            patina_ir::WIDE_THING_BYTES
        } else {
            patina_ir::THING_BYTES
        };
        let param = |name: &str| self.types.param_of(&iface, "offering-near", name);
        let (which, space, shape, filter, max) = (
            param("which")?,
            param("space")?,
            param("shape")?,
            param("filter")?,
            param("max")?,
        );
        let at = self
            .types
            .layouts
            .offsets([&which, &space, &shape, &filter, &max]);
        let size = (at[4] + self.types.size(&max)).next_multiple_of(8);
        let by_trait = self.types.case(&which, "trait-shape")?;
        let which_at = at[0] + self.types.variant_payload(&which)?;
        let sphere = self.types.case(&shape, "sphere")?;
        let sphere_at = at[2] + self.types.variant_payload(&shape)?;
        let (players_at, _) = self.types.field(&filter, "include-players")?;

        let mut b = FnBuilder::new(
            NEAR,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let (trait_id, shape_id, within) = (b.param(0), b.param(1), b.param(2));
        let centre = [b.param(3), b.param(4), b.param(5)];
        let args = Self::alloc(&mut b, size, 8);
        // Everything not said is nothing: this world (`{0, 0}`), an empty filter.
        b.emit(Inst::Zero {
            dst: l(args),
            len: i32c(size as i32),
        });
        b.store(MemTy::U8, l(args), at[0], i32c(by_trait as i32));
        b.store(MemTy::I64, l(args), which_at, l(trait_id));
        b.store(MemTy::I64, l(args), which_at + 8, l(shape_id));
        b.store(MemTy::U8, l(args), at[2], i32c(sphere as i32));
        for (k, c) in centre.iter().enumerate() {
            b.store(MemTy::F64, l(args), sphere_at + 8 * k as u32, l(*c));
        }
        let radius = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(within));
        b.store(MemTy::I32, l(args), sphere_at + 24, l(radius));
        // Players' bodies among them, as an entity search has them.
        b.store(MemTy::U8, l(args), at[3] + players_at, i32c(1));
        b.store(MemTy::I32, l(args), at[4], i32c(self.search_max()));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        b.emit(Inst::Call {
            callee: near,
            args: vec![l(args), l(rp)],
            results: vec![],
        });
        self.tick_limit(
            &mut b,
            m,
            &ret,
            rp,
            Some((i32c(1), l(within))),
            vec![i32c(0), i32c(0)],
        )?;
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the world was not searched",
            &[],
            &[("too-large", self.search_too_large())],
        )?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        // As things: the handle, then no lasting id and no component; or, wide,
        // the handle, the offer and the lasting form.
        let room = b.bin32(BinOp::Mul, l(n), i32c(item as i32));
        let room = b.bin32(BinOp::Add, l(room), i32c(8));
        let list = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(8)],
            &[ValTy::I32],
        )[0];
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let from = b.bin32(BinOp::Mul, l(i), i32c(stride as i32));
            let from = b.bin32(BinOp::Add, l(rows), l(from));
            let to = b.bin32(BinOp::Mul, l(i), i32c(item as i32));
            let to = b.bin32(BinOp::Add, l(list), l(to));
            let handle = b.load(MemTy::I64, l(from), handle_at);
            match lasting {
                None => {
                    b.store(MemTy::I64, l(to), 0, l(handle));
                    b.store(MemTy::I64, l(to), 8, i64c(0));
                    b.store(MemTy::I64, l(to), 16, i64c(0));
                }
                Some((offer_at, case_at, payload_at, cell)) => {
                    let offer = b.load(MemTy::I64, l(from), offer_at);
                    let case = b.load(MemTy::U8, l(from), case_at);
                    let first = b.load(MemTy::I64, l(from), payload_at);
                    let is_cell = b.bin32(BinOp::Eq, l(case), i32c(cell as i32));
                    let (second, xy, zc) = (
                        b.set(ValTy::I64, Expr::Op(i64c(0))),
                        b.set(ValTy::I64, Expr::Op(i64c(0))),
                        b.set(ValTy::I64, Expr::Op(i64c(0))),
                    );
                    b.if_(l(is_cell), |b| {
                        let lo = b.load(MemTy::I64, l(from), payload_at + 8);
                        b.assign(second, Expr::Op(l(lo)));
                        let x = b.load(MemTy::I32, l(from), payload_at + 16);
                        let y = b.load(MemTy::I32, l(from), payload_at + 20);
                        let z = b.load(MemTy::I32, l(from), payload_at + 24);
                        let x = b.un(UnOp::ExtendU, ValTy::I32, l(x));
                        let y = b.un(UnOp::ExtendU, ValTy::I32, l(y));
                        let y = b.bin64(BinOp::Shl, l(y), i64c(32));
                        b.assign(xy, Expr::Bin(BinOp::Or, ValTy::I64, l(x), l(y)));
                        let z = b.un(UnOp::ExtendU, ValTy::I32, l(z));
                        b.assign(zc, Expr::Bin(BinOp::Or, ValTy::I64, l(z), i64c(1 << 32)));
                    });
                    store_wide(
                        b,
                        to,
                        [l(handle), l(offer), l(first), l(second), l(xy), l(zc)],
                    );
                }
            }
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(list), l(n)]);
        Ok(b.finish())
    }

    /// One of the query entries the lowered code calls: `(has_region, within, x,
    /// y, z) -> (list, n)`, by a trait and its shape or by component types. With
    /// `near`, a search in a region finds blocks too ([`NEAR`]); and when the
    /// mod's code never searches for it everywhere, that is all the entry does.
    fn query_entry(name: String, by: Result<(u64, u64), (Operand, usize)>, near: Near) -> Function {
        let mut b = FnBuilder::new(
            name,
            vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64],
            vec![ValTy::I32, ValTy::I32],
        );
        if let (Ok((trait_id, shape)), Near::Region | Near::RegionAndEverywhere) = (&by, near) {
            let near_search = |b: &mut FnBuilder| {
                let r = b.call_fn(
                    NEAR,
                    vec![
                        i64c(*trait_id as i64),
                        i64c(*shape as i64),
                        l(b.param(1)),
                        l(b.param(2)),
                        l(b.param(3)),
                        l(b.param(4)),
                    ],
                    &[ValTy::I32, ValTy::I32],
                );
                b.ret(vec![l(r[0]), l(r[1])]);
            };
            if near == Near::Region {
                near_search(&mut b);
                return b.finish();
            }
            b.if_(l(b.param(0)), near_search);
        }
        let (components, first, second) = match by {
            Ok((trait_id, shape)) => (0, i64c(trait_id as i64), i64c(shape as i64)),
            // Nothing in the mod carries it: nothing is found, and nothing asked.
            Err((_, 0)) => {
                b.ret(vec![i32c(0), i32c(0)]);
                return b.finish();
            }
            Err((types, n)) => {
                let at = b.un(UnOp::ExtendU, ValTy::I32, types);
                (1, l(at), i64c(n as i64))
            }
        };
        let r = b.call_fn(
            FIND,
            vec![
                i32c(components),
                first,
                second,
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
            ],
            &[ValTy::I32, ValTy::I32],
        );
        if !patina_ir::lower::wide_things() {
            b.ret(vec![l(r[0]), l(r[1])]);
            return b.finish();
        }
        // Wide: each (entity, its lasting id, the component) as its handle, its
        // offer (the component) and its lasting form (the entity's id).
        let (rows, n) = (r[0], r[1]);
        let room = b.bin32(BinOp::Mul, l(n), i32c(patina_ir::WIDE_THING_BYTES as i32));
        let room = b.bin32(BinOp::Add, l(room), i32c(8));
        let list = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(room), i32c(8)],
            &[ValTy::I32],
        )[0];
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let from = b.bin32(BinOp::Mul, l(i), i32c(patina_ir::THING_BYTES as i32));
            let from = b.bin32(BinOp::Add, l(rows), l(from));
            let to = b.bin32(BinOp::Mul, l(i), i32c(patina_ir::WIDE_THING_BYTES as i32));
            let to = b.bin32(BinOp::Add, l(list), l(to));
            let handle = b.load(MemTy::I64, l(from), 0);
            let id = b.load(MemTy::I64, l(from), 8);
            let component = b.load(MemTy::I64, l(from), 16);
            store_wide(
                b,
                to,
                [l(handle), l(component), l(id), i64c(0), i64c(0), i64c(0)],
            );
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(list), l(n)]);
        b.finish()
    }

    /// [`patina_ir::thing_on_entry`] of trait `t`: `entity.offering-on` for the
    /// entity at `handle`, by the trait and its shape; the first row, as a thing (in
    /// a mod whose things are wide, with its lasting form), or none
    /// [crossmod-1 T, the engine's E6].
    pub fn thing_on_fn(
        &self,
        m: &mut Module,
        prelude: &HostPrelude,
        t: u16,
        wide: bool,
    ) -> Result<Function, String> {
        let iface = self.entity_if();
        let (offering_on, sig) = self.import(m, &iface, "offering-on")?;
        let ret = self.types.result_of(&iface, "offering-on")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let which = self.types.param_of(&iface, "offering-on", "which")?;
        let by_trait = self.types.case(&which, "trait-shape")?;
        let width = if wide { 6 } else { 3 };
        let mut results = vec![ValTy::I32];
        results.extend(std::iter::repeat_n(ValTy::I64, width));
        let mut b = FnBuilder::new(patina_ir::thing_on_entry(t), vec![ValTy::I64], results);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.param(0)),
            i32c(by_trait as i32),
            i64c(crate::offers::trait_id(prelude, t) as i64),
            i64c(crate::offers::shape_id(prelude, t) as i64),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: offering_on,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "asking an entity for a trait's thing")?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(n));
        b.if_(l(none), |b| {
            let mut back = vec![i32c(0)];
            back.extend(std::iter::repeat_n(i64c(0), width));
            b.ret(back);
        });
        // `offer-ref { entity, id, component }`, the lower type id first.
        let handle = b.load(MemTy::I64, l(rows), 0);
        let id = b.load(MemTy::I64, l(rows), 8);
        let component = b.load(MemTy::I64, l(rows), 16);
        let back = if wide {
            vec![
                i32c(1),
                l(handle),
                l(component),
                l(id),
                i64c(0),
                i64c(0),
                i64c(0),
            ]
        } else {
            vec![i32c(1), l(handle), l(id), l(component)]
        };
        b.ret(back);
        Ok(b.finish())
    }

    /// `patina.query.trait.<Trait>`: the things that offer a trait other mods can
    /// name, in the shape this mod was built against: whichever mod's they are,
    /// by what each mod declares it offers. With `near` (the mod offers the trait
    /// nowhere itself), a search in a region finds block cells too [E7].
    pub fn query_trait_fn(name: &str, trait_id: u64, shape: u64, near: Near) -> Function {
        Self::query_entry(
            patina_ir::query_trait_entry(name),
            Ok((trait_id, shape)),
            near,
        )
    }

    /// The component type ids `own`, as the list a search by components reads.
    fn type_list(m: &mut Module, own: &[u64]) -> Operand {
        let bytes: Vec<u8> = own.iter().flat_map(|id| id.to_le_bytes()).collect();
        Operand::Data(m.data(bytes))
    }

    /// The same for a trait only this mod can name: the component types that
    /// offer it are the mod's own, known here.
    pub fn query_own_trait_fn(m: &mut Module, name: &str, own: &[u64]) -> Function {
        let types = Self::type_list(m, own);
        Self::query_entry(
            patina_ir::query_trait_entry(name),
            Err((types, own.len())),
            Near::No,
        )
    }

    /// `patina.query.component.<Component>`: the entities carrying a component of
    /// the mod, by its type id.
    pub fn query_component_fn(m: &mut Module, name: &str, component: u64) -> Function {
        let types = Self::type_list(m, &[component]);
        Self::query_entry(
            patina_ir::query_component_entry(name),
            Err((types, 1)),
            Near::No,
        )
    }

    /// [`HOST_CALL`]: `calls.call` on an `offer` target: the host runs the function
    /// the thing's component's mod offers for `method`, inside this run. What it
    /// refuses fails the run here, with its reason. With `found`, a thing with no
    /// component is one a region search found ([`NEAR`]): `calls.call-on` its
    /// handle, entity or block alike [E7]. With `failing`, [`HOST_CALL_FAILING`].
    pub fn trait_host_call_fn(
        &self,
        m: &mut Module,
        found: bool,
        failing: bool,
    ) -> Result<Function, String> {
        let iface = self.calls_if();
        let (call, sig) = self.import(m, &iface, "call")?;
        let ret = self.types.result_of(&iface, "call")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let target = self.types.param_of(&iface, "call", "target")?;
        let offer = self.types.case(&target, "offer")?;
        let mut b = FnBuilder::new(
            if failing {
                HOST_CALL_FAILING
            } else {
                HOST_CALL
            },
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
        let call = Inst::Call {
            callee: call,
            args,
            results: vec![],
        };
        if found {
            let (call_on, on_sig) = self.import(m, &iface, "call-on")?;
            let on_ret = self.types.result_of(&iface, "call-on")?;
            // One answer read for both: they must be laid out alike.
            let same = self.types.size(&on_ret) == self.types.size(&ret)
                && self.types.result_payload(&on_ret)?.0 == po;
            if !same {
                return Err("calls.call-on no longer answers as calls.call does: update the Manifold backend".into());
            }
            let subject = self.types.param_of(&iface, "call-on", "subject")?;
            let found_case = self.types.case(&subject, "found")?;
            let mut on_args = fill(
                vec![i32c(found_case as i32), l(b.param(0))],
                &self.types.flat(&subject)?,
            );
            on_args.extend([l(b.param(2)), l(b.param(3)), l(b.param(4)), l(rp)]);
            self.checked_read(&on_sig, &on_args, &b)?;
            let is_found = b.un(UnOp::Eqz, ValTy::I64, l(b.param(1)));
            b.if_else(
                l(is_found),
                |b| {
                    b.emit(Inst::Call {
                        callee: call_on,
                        args: on_args,
                        results: vec![],
                    })
                },
                |b| b.emit(call),
            );
        } else {
            b.emit(call);
        }
        // A failing function's `failed` is its answer, not a refusal: the answer's
        // error tag is let go before the refusal reads it, and kept here.
        let answered = if failing {
            let err = err.as_ref().ok_or("calls.call has no error type")?;
            let k = self.types.case(err, "failed")?;
            let is_err = b.load(MemTy::U8, l(rp), 0);
            let case = b.load(MemTy::U8, l(rp), po);
            let is_failed = b.bin32(BinOp::Eq, l(case), i32c(k as i32));
            let answered = b.bin32(BinOp::And, l(is_err), l(is_failed));
            b.if_(l(answered), |b| b.store(MemTy::U8, l(rp), 0, i32c(0)));
            Some(answered)
        } else {
            None
        };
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
        let Some(answered) = answered else {
            let bytes = b.load(MemTy::I32, l(rp), po);
            let len = b.load(MemTy::I32, l(rp), po + 4);
            b.ret(vec![l(bytes), l(len)]);
            return Ok(b.finish());
        };
        // `failed`: the callee's error's bytes, marked.
        let vp = self
            .types
            .variant_payload(&err.ok_or("calls.call has no error type")?)?;
        let (bytes, len) = (b.local(ValTy::I32), b.local(ValTy::I32));
        b.if_else(
            l(answered),
            |b| {
                let x = b.load(MemTy::I32, l(rp), po + vp);
                let n = b.load(MemTy::I32, l(rp), po + vp + 4);
                let marked = b.bin32(BinOp::Or, l(n), i32c(crate::xcalls::FAILED_BIT));
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(marked)));
            },
            |b| {
                let x = b.load(MemTy::I32, l(rp), po);
                let n = b.load(MemTy::I32, l(rp), po + 4);
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(n)));
            },
        );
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
        let results = patina_ir::lower::flat_result(tf.ret, tf.fails);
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
            fixed += wire::sized(&mut b, *ty, &locals, &mut k, &mut texts);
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
            if tf.fails.is_some() {
                HOST_CALL_FAILING
            } else {
                HOST_CALL
            },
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
        // The length only for a function that can fail: any other keeps its bytes.
        let n = match tf.fails {
            Some(_) => b.set(ValTy::I32, Expr::Op(l(r[1]))),
            None => p,
        };
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        crate::xcalls::decode_answer(&mut b, tf.ret, tf.fails, p, n, &outs);
        b.ret(outs.into_iter().map(l).collect());
        b.finish()
    }
}

impl Glue<'_> {
    /// [`patina_ir::trait_each_entry`] of function `method` of trait `t`:
    /// `patina.each.<Trait>.<fn>(rows, n, params…)`, a loop's calls on each thing of
    /// a narrow list [lists-seams S6]. Its rows are `calls.call-each`'s offer-refs
    /// as they are (handle, lasting id, component). In list order, a thing of the
    /// mod's own (`own`, by type id) is called through the trait's entry, which
    /// calls its function directly; each run of other things between them goes to
    /// the host in one `call-each`, the arguments encoded once (`same`). A refusal
    /// of the whole call, and any thing's outcome but `returned`, fails the run in
    /// the words a single call through the trait uses. With no `method_id` (a trait
    /// only this mod can name) each thing goes through the trait's entry.
    pub fn trait_each_fn(
        &self,
        m: &mut Module,
        prelude: &HostPrelude,
        t: u16,
        method: usize,
        own: &[u64],
        method_id: Option<u64>,
    ) -> Result<Function, String> {
        let tr = &prelude.traits[t as usize];
        let tf = &tr.fns[method];
        let name = format!("{}.{}", tr.name, tf.name);
        let mut params = vec![ValTy::I32, ValTy::I32];
        for (_, ty) in &tf.params {
            params.extend(flat(*ty));
        }
        let results = patina_ir::lower::flat_result(tf.ret, tf.fails);
        let mut b = FnBuilder::new(patina_ir::trait_each_entry(&name), params.clone(), vec![]);
        let (rows, n) = (b.param(0), b.param(1));
        let arg_locals: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        let row_bytes = patina_ir::THING_BYTES as i32;
        let single = patina_ir::trait_entry(&name);
        // One thing through the trait's entry.
        let one = |b: &mut FnBuilder, row: Local| {
            let mut args: Vec<Operand> = (0..3)
                .map(|k| l(b.load(MemTy::I64, l(row), 8 * k)))
                .collect();
            args.extend(arg_locals.iter().map(|x| l(*x)));
            b.call_fn(&single, args, &results);
        };
        let Some(method_id) = method_id else {
            let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(i), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Mul, l(i), i32c(row_bytes));
                let row = b.bin32(BinOp::Add, l(rows), l(off));
                one(b, row);
                b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                b.emit(Inst::Br(0));
            });
            b.ret(vec![]);
            return Ok(b.finish());
        };
        // The arguments, once.
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for (_, ty) in &tf.params {
            fixed += wire::sized(&mut b, *ty, &arg_locals, &mut k, &mut texts);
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
        for (_, ty) in &tf.params {
            wire::encode(&mut b, *ty, &arg_locals, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));

        let iface = self.calls_if();
        let (call_each, sig) = self.import(m, &iface, "call-each")?;
        let ret = self.types.result_of(&iface, "call-each")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let reply = ok.ok_or("call-each answers nothing")?;
        let (outcomes_at, _) = self.types.field(&reply, "outcomes")?;
        let each_args = self.types.param_of(&iface, "call-each", "args")?;
        let same = self.types.case(&each_args, "same")?;
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut call_args = vec![i64c(method_id as i64)];
        let (from, count) = (b.local(ValTy::I32), b.local(ValTy::I32));
        call_args.extend([l(from), l(count)]);
        call_args.extend(fill(
            vec![i32c(same as i32), l(buf), l(len)],
            &self.types.flat(&each_args)?,
        ));
        call_args.push(l(rp));
        self.checked_read(&sig, &call_args, &b)?;
        let (gone, gl) = Self::text(
            m,
            "a call through a trait: the thing is gone, or no longer offers it",
        );
        let (cant, cl) = Self::text(m, "a call through a trait: it can't be called");
        let (failed, fl) = Self::text(m, "a call through a trait: it failed");
        // The things from `start` to `end` in one `call-each`.
        let flush = |b: &mut FnBuilder, start: Local, end: Local| {
            let some = b.bin32(BinOp::GtS, l(end), l(start));
            b.if_(l(some), |b| {
                let off = b.bin32(BinOp::Mul, l(start), i32c(row_bytes));
                let at = b.bin32(BinOp::Add, l(rows), l(off));
                b.assign(from, Expr::Op(l(at)));
                let c = b.bin32(BinOp::Sub, l(end), l(start));
                b.assign(count, Expr::Op(l(c)));
                b.emit(Inst::Call {
                    callee: call_each.clone(),
                    args: call_args.clone(),
                    results: vec![],
                });
                // Refused whole (too many things, too many bytes): its words.
                let is_err = b.load(MemTy::U8, l(rp), 0);
                b.if_(l(is_err), |b| {
                    let p = b.load(MemTy::I32, l(rp), po);
                    let n = b.load(MemTy::I32, l(rp), po + 4);
                    b.call_fn(crate::glue_ext::FAIL_HERE, vec![l(p), l(n)], &[]);
                    b.emit(Inst::Trap);
                });
                let op = b.load(MemTy::I32, l(rp), po + outcomes_at);
                let on = b.load(MemTy::I32, l(rp), po + outcomes_at + 4);
                let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GeS, l(j), l(on));
                    b.emit(Inst::BrIf(l(done), 1));
                    let at = b.bin32(BinOp::Add, l(op), l(j));
                    let o = b.load(MemTy::U8, l(at), 0);
                    for (code, wp, wl) in [(1, &failed, &fl), (2, &gone, &gl), (3, &cant, &cl)] {
                        let is = b.bin32(BinOp::Eq, l(o), i32c(code));
                        b.if_(l(is), |b| {
                            b.call_fn(
                                crate::glue_ext::FAIL_HERE,
                                vec![wp.clone(), wl.clone()],
                                &[],
                            );
                            b.emit(Inst::Trap);
                        });
                    }
                    b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                    b.emit(Inst::Br(0));
                });
            });
        };
        let start = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(i), i32c(row_bytes));
            let row = b.bin32(BinOp::Add, l(rows), l(off));
            let component = b.load(MemTy::I64, l(row), 16);
            let mine = b.set(ValTy::I32, Expr::Op(i32c(0)));
            for id in own {
                let is = b.bin64(BinOp::Eq, l(component), i64c(*id as i64));
                b.assign(mine, Expr::Bin(BinOp::Or, ValTy::I32, l(mine), l(is)));
            }
            b.if_(l(mine), |b| {
                flush(b, start, i);
                one(b, row);
                let next = b.bin32(BinOp::Add, l(i), i32c(1));
                b.assign(start, Expr::Op(l(next)));
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        flush(&mut b, start, n);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.item_trait.<Trait>.<fn>(params…)`: function `method` of trait `t`,
    /// on the item run's own stack (the record at the item global), through the
    /// one item component of its kind that offers it: `calls.call-on-item` by the
    /// stack's place and `method_id` [items-1, R12.5]. `missing` (an empty slot,
    /// a kind none of whose components offers it) does nothing; any other refusal
    /// fails the run in words. The function gives nothing and can't fail (P0908);
    /// with no `method_id` (a trait only this mod can name) it does nothing.
    pub fn item_trait_thunk(
        &self,
        m: &mut Module,
        prelude: &HostPrelude,
        t: u16,
        method: usize,
        method_id: Option<u64>,
    ) -> Result<Function, String> {
        let tr = &prelude.traits[t as usize];
        let tf = &tr.fns[method];
        let name = format!("{}.{}", tr.name, tf.name);
        let mut params = Vec::new();
        let mut args: Vec<patina_sema::Ty> = Vec::new();
        for (_, ty) in &tf.params {
            args.push(*ty);
            params.extend(flat(*ty));
        }
        let mut b = FnBuilder::new(patina_ir::item_trait_entry(&name), params.clone(), vec![]);
        let Some(method_id) = method_id else {
            b.ret(vec![]);
            return Ok(b.finish());
        };
        let g = self.item_global(m);
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let holder = b.load(MemTy::I64, l(r), crate::item_kinds::REC_HOLDER);
        let section = b.load(MemTy::I32, l(r), crate::item_kinds::REC_SECTION);
        let index = b.load(MemTy::I32, l(r), crate::item_kinds::REC_INDEX);
        // The arguments as bytes, as a call through a trait on a thing sends them.
        let locals: Vec<Local> = (0..params.len()).map(|i| b.param(i)).collect();
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for ty in &args {
            fixed += wire::sized(&mut b, *ty, &locals, &mut k, &mut texts);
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
        for ty in &args {
            wire::encode(&mut b, *ty, &locals, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let iface = self.calls_if();
        let (call, sig) = self.import(m, &iface, "call-on-item")?;
        let ret = self.types.result_of(&iface, "call-on-item")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let call_args = vec![
            l(holder),
            l(section),
            l(index),
            i64c(method_id as i64),
            l(buf),
            l(len),
            l(rp),
        ];
        self.checked_read(&sig, &call_args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args: call_args,
            results: vec![],
        });
        // `missing`: nothing on the stack offers it.
        let err = err.as_ref().ok_or("calls.call-on-item has no error type")?;
        let missing = self.types.case(err, "missing")?;
        let is_err = b.load(MemTy::U8, l(rp), 0);
        let case = b.load(MemTy::U8, l(rp), po);
        let is_missing = b.bin32(BinOp::Eq, l(case), i32c(missing as i32));
        let none = b.bin32(BinOp::And, l(is_err), l(is_missing));
        b.if_(l(none), |b| b.ret(vec![]));
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "a call on the item's stack through a trait",
            &[],
            &[("unavailable", "it can't be called")],
        )?;
        b.ret(vec![]);
        Ok(b.finish())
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

/// A remote entry's guard that never asks for the caller's frames: a dependency's
/// function, when nothing of the caller's mod can be reached back (it offers no
/// trait, the one way another mod's code comes back to its components, X3).
pub fn remote_guard_never_fn(name: &str) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I64, ValTy::I64], vec![ValTy::I32]);
    b.ret(vec![i32c(0)]);
    b.finish()
}

/// The guard of a callee whose code reaches other entities but can touch only
/// `elsewhere` of the mod's components (`patina_sema::access::Access::
/// guard_reads_frames`): `(frame table, own handle, target's handle) -> bool`. The
/// caller's frames go to the host around the call when it is called on the
/// caller's own entity, or when the caller holds a frame of one of those.
pub fn remote_guard_framed_fn(name: &str, elsewhere: &[u16]) -> Function {
    let mut b = FnBuilder::new(
        name,
        vec![ValTy::I32, ValTy::I64, ValTy::I64],
        vec![ValTy::I32],
    );
    let (ctx, own, target) = (b.param(0), b.param(1), b.param(2));
    for &c in elsewhere {
        let frame = b.load(MemTy::I32, l(ctx), patina_ir::lower::ctx_offset(c));
        b.if_(l(frame), |b| b.ret(vec![i32c(1)]));
    }
    let same = b.bin64(BinOp::Eq, l(own), l(target));
    b.ret(vec![l(same)]);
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

/// `resolve(id) -> handle`: the entity with lasting id `id`, found again; the run
/// fails, saying the thing is gone, when it is.
pub const RESOLVE: &str = "patina.thing.resolve";
/// `call_on_cell(space, space, x, y, z, method, args, len) -> (bytes, len)`: a
/// call through a trait on another mod's block cell, by the cell [E7].
pub const CALL_ON_CELL: &str = "patina.trait.call_on_cell";

/// A wide thing's six values at `to` (its item in a list): its handle, its
/// offer, then its lasting form (an entity's id; or a cell: its world's two
/// halves, x and y in one value, z and the case in the last).
fn store_wide(b: &mut FnBuilder, to: Local, v: [Operand; 6]) {
    for (k, x) in v.into_iter().enumerate() {
        b.store(MemTy::I64, l(to), 8 * k as u32, x);
    }
}

impl Glue<'_> {
    /// [`RESOLVE`].
    pub fn resolve_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_if();
        let (resolve, sig) = self.import(m, &iface, "resolve-id")?;
        let ret = self.types.result_of(&iface, "resolve-id")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("resolve-id gives nothing")?)?;
        let (gone, gone_len) = Self::text(m, "the thing is gone");
        let mut b = FnBuilder::new(RESOLVE, vec![ValTy::I64], vec![ValTy::I64]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(b.param(0)), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "a thing was not found again")?;
        let some = b.load(MemTy::U8, l(rp), po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(none), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![gone.clone(), gone_len.clone()],
                &[],
            );
        });
        let h = b.load(MemTy::I64, l(rp), po + opt_po);
        b.ret(vec![l(h)]);
        Ok(b.finish())
    }

    /// [`CALL_ON_CELL`]: `calls.call-on` with `subject::block-offer` of the cell.
    pub fn call_on_cell_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.calls_if();
        let (call_on, sig) = self.import(m, &iface, "call-on")?;
        let ret = self.types.result_of(&iface, "call-on")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let subject = self.types.param_of(&iface, "call-on", "subject")?;
        let cell = self.types.case(&subject, "block-offer")?;
        let mut b = FnBuilder::new(
            CALL_ON_CELL,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut args = fill(
            vec![
                i32c(cell as i32),
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
            ],
            &self.types.flat(&subject)?,
        );
        args.extend([l(b.param(5)), l(b.param(6)), l(b.param(7)), l(rp)]);
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call_on,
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
                ("missing", "the block is gone, or no longer offers it"),
                ("unavailable", "it can't be called"),
            ],
        )?;
        let bytes = b.load(MemTy::I32, l(rp), po);
        let len = b.load(MemTy::I32, l(rp), po + 4);
        b.ret(vec![l(bytes), l(len)]);
        Ok(b.finish())
    }

    /// `patina.trait.<Trait>.<fn>` in a mod whose things are wide: the thing is
    /// its handle, its offer and its lasting form, and the call goes by those two
    /// alone, so a thing kept past the tick is called as one found in it [E7]:
    ///
    /// - one of the mod's own components (by its type id): the entity found again
    ///   by its id, and its function called directly;
    /// - one of the mod's own block types (by its offer id): its function called
    ///   directly, with the cell as `block`;
    /// - another mod's entity: found again by its id, through the host as rung 8's
    ///   (`calls.call`);
    /// - another mod's block: through the host by its cell (`calls.call-on`).
    #[allow(clippy::too_many_arguments)]
    pub fn wide_trait_thunk(
        &self,
        m: &mut Module,
        prelude: &HostPrelude,
        t: u16,
        method: usize,
        own: &[(u64, String)],
        own_blocks: &[(u64, String, String)],
        method_id: Option<u64>,
    ) -> Result<Function, String> {
        let tr = &prelude.traits[t as usize];
        let tf = &tr.fns[method];
        let name = format!("{}.{}", tr.name, tf.name);
        let mut params = vec![ValTy::I64; 6];
        let mut args: Vec<patina_sema::Ty> = Vec::new();
        for (_, ty) in &tf.params {
            args.push(*ty);
            params.extend(flat(*ty));
        }
        let results = patina_ir::lower::flat_result(tf.ret, tf.fails);
        let mut b = FnBuilder::new(
            patina_ir::trait_entry(&name),
            params.clone(),
            results.clone(),
        );
        let (offer, v2, v3, v4, v5) = (b.param(1), b.param(2), b.param(3), b.param(4), b.param(5));
        let values: Vec<Local> = (6..params.len()).map(|i| b.param(i)).collect();
        // One of the mod's own components: straight to its function.
        for (type_id, entry) in own {
            let is = b.bin64(BinOp::Eq, l(offer), i64c(*type_id as i64));
            b.if_(l(is), |b| {
                let handle = b.call_fn(RESOLVE, vec![l(v2)], &[ValTy::I64])[0];
                let mut call_args = vec![l(handle), l(v2)];
                call_args.extend(values.iter().map(|v| l(*v)));
                let r = b.call_fn(entry, call_args, &results);
                b.ret(r.into_iter().map(l).collect());
            });
        }
        // The arguments as bytes, for a block's function or another mod's.
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for ty in &args {
            fixed += wire::sized(&mut b, *ty, &values, &mut k, &mut texts);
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
        for ty in &args {
            wire::encode(&mut b, *ty, &values, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        // The cell, from the lasting form.
        let x = b.un(UnOp::Wrap, ValTy::I64, l(v4));
        let y64 = b.bin64(BinOp::ShrU, l(v4), i64c(32));
        let y = b.un(UnOp::Wrap, ValTy::I64, l(y64));
        let z = b.un(UnOp::Wrap, ValTy::I64, l(v5));
        let reply_ptr = b.set(ValTy::I32, Expr::Op(i32c(0)));
        // Its length, read only for a function that can fail (a failure is marked
        // there, [`crate::xcalls::FAILED_BIT`]); any other keeps its bytes.
        let reply_len = tf
            .fails
            .is_some()
            .then(|| b.set(ValTy::I32, Expr::Op(i32c(0))));
        let decided = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut failed = Ok(());
        // One of the mod's own block types: its function, on the cell.
        for (offer_id, entry, key) in own_blocks {
            let is = b.bin64(BinOp::Eq, l(offer), i64c(*offer_id as i64));
            b.if_(l(is), |b| {
                let ty = match self.block_type_id(m, b, key) {
                    Ok(ty) => ty,
                    Err(e) => {
                        failed = Err(e);
                        return;
                    }
                };
                let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
                let r = b.call_fn(
                    entry,
                    vec![
                        l(bundle),
                        l(v2),
                        l(v3),
                        l(x),
                        l(y),
                        l(z),
                        l(ty),
                        l(buf),
                        l(len),
                    ],
                    &[ValTy::I32, ValTy::I32],
                );
                b.assign(reply_ptr, Expr::Op(l(r[0])));
                if let Some(rl) = reply_len {
                    b.assign(rl, Expr::Op(l(r[1])));
                }
                b.assign(decided, Expr::Op(i32c(1)));
            });
        }
        failed?;
        match method_id {
            Some(method_id) => {
                let undecided = b.un(UnOp::Eqz, ValTy::I32, l(decided));
                b.if_(l(undecided), |b| {
                    let tag = b.bin64(BinOp::ShrU, l(v5), i64c(32));
                    let cell = b.un(UnOp::Wrap, ValTy::I64, l(tag));
                    b.if_else(
                        l(cell),
                        |b| {
                            let r = b.call_fn(
                                CALL_ON_CELL,
                                vec![
                                    l(v2),
                                    l(v3),
                                    l(x),
                                    l(y),
                                    l(z),
                                    i64c(method_id as i64),
                                    l(buf),
                                    l(len),
                                ],
                                &[ValTy::I32, ValTy::I32],
                            );
                            b.assign(reply_ptr, Expr::Op(l(r[0])));
                            if let Some(rl) = reply_len {
                                b.assign(rl, Expr::Op(l(r[1])));
                            }
                        },
                        |b| {
                            let handle = b.call_fn(RESOLVE, vec![l(v2)], &[ValTy::I64])[0];
                            let r = b.call_fn(
                                if tf.fails.is_some() {
                                    HOST_CALL_FAILING
                                } else {
                                    HOST_CALL
                                },
                                vec![l(handle), l(offer), i64c(method_id as i64), l(buf), l(len)],
                                &[ValTy::I32, ValTy::I32],
                            );
                            b.assign(reply_ptr, Expr::Op(l(r[0])));
                            if let Some(rl) = reply_len {
                                b.assign(rl, Expr::Op(l(r[1])));
                            }
                        },
                    );
                });
            }
            None => {
                let why = format!("nothing in this mod offers `{}` for this thing", tr.name);
                let (wp, wl) = Self::text(m, &why);
                let undecided = b.un(UnOp::Eqz, ValTy::I32, l(decided));
                b.if_(l(undecided), |b| {
                    b.call_fn(crate::glue_ext::FAIL_HERE, vec![wp, wl], &[]);
                });
            }
        }
        let p = b.set(ValTy::I32, Expr::Op(l(reply_ptr)));
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        crate::xcalls::decode_answer(&mut b, tf.ret, tf.fails, p, reply_len.unwrap_or(p), &outs);
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }
}
