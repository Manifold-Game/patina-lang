//! A creature's members on Manifold [H6, rung 12; engine asks E6 to E9]: what the
//! prelude's creature members call.
//!
//! - **Memories** (`brain.recall`, `remember`, `forget`): the agent's memory of a
//!   kind, a postcard `MemoryValue` (`Flag` 0, `Int` 1, `Number` 3, `Position` 5,
//!   `Entity` 6: an entity's handle and lasting id). `recall` is typed by the kind,
//!   so its glue is one per shape of answer the mod asks for; so is `remember`'s.
//!   `remember`'s `for:` is its lifetime in ticks at the world's rate. A kind of
//!   a tick or of a list of entities is written as data declares it
//!   ([`declared_shape`], creatures-1): a tick (`Tick` 2) is how long ago it was,
//!   on the play clock (`world-time.tick` less it, at the world's rate); a list
//!   (`EntityList` 7) its entities, at most as many as the kind holds. A tag
//!   (`Tag` 4, engine E2) is a `manifold:tag` dense id: a script's key
//!   (`@game:tag/shiny`, the host's `game:shiny`) is looked up at `remember`
//!   (`entity.asset-id`; one this world lacks fails the run) and turned back at
//!   `recall` (`entity.asset-key`).
//! - **A drop** (`ItemDrop.kind`, `count`, `dropped_by`): `amounts.read-drop`, its
//!   kind turned back into its key.
//! - **The carry** (`Carrier.held`, `take`, `drop_here`): `brain.carried`,
//!   `amounts.take-carried` (a held stack, the drop gone when the run commits)
//!   and `brain.put-down`.
//! - **A container a setting points at** (`Container.put`, `put_or_drop`): the
//!   placed thing's entity now, and `amounts.place` into its own container; no
//!   room is `.full` for `put`, and for `put_or_drop` the rest goes on the ground
//!   beside it, in its world space.
//! - **A look and a play** (`Entity.look_at`, `play_animation`): the entity op
//!   `Face` toward the point, submitted as the mod (a brain task's own face is the
//!   task's, let go when it ends, E9; a handler's holds), and `model-pose.play`.
//!
//! - **Keeping awake** (`brain.keep_awake = …`, H7): `brain.set-keep-awake`.
//! - **A style** (`brain.style`, `brain.style = @game:tame`, H6; engine E1):
//!   `brain.style` and `brain.set-style`, by the style's key; an unknown key, or a
//!   body with no brain, fails the run at the set, in the engine's words.
//! - **An event a brain hears** (`Event([Script("spooked")])`, H6): an `emit` of
//!   it also raises the brain's signal of that name (`brain.raise-event`) on the
//!   emitting entity, found by its lasting id (the emit's subject); an entity with
//!   no brain hears nothing, and the run goes on.
//! - **Following along** (`brain.activity`, `brain.target`, creatures-1): the
//!   running activity's key as an `Activity`, and the target's handle with its
//!   lasting id (none when the target has none: it is gone).
//!
//! What the engine refuses fails the run at the call, in its words.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::codec::VARINT_WRITE;
use crate::glue::Glue;
use crate::glue_ext::{CallWords, FAIL_HERE, Gives};

/// What a run that meets a carried drop with no lasting id says.
pub const NO_LASTING_ID: &str =
    "the drop the creature carries has no lasting id, so a script can't hold it";

/// One of the creature's members, as the backend lowers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Member {
    Recall,
    Remember,
    Forget,
    DropKind,
    DropCount,
    DropBy,
    Held,
    Take,
    PutDown,
    Put,
    PutOrDrop,
    Face,
    Play,
    Activity,
    Target,
    KeepAwake,
    RaiseEvent,
    Style,
    SetStyle,
}

impl Member {
    /// The member a prelude target names.
    pub fn of_target(target: &str) -> Option<Member> {
        Some(match target {
            "Brain.recall" => Member::Recall,
            "Brain.remember" => Member::Remember,
            "Brain.forget" => Member::Forget,
            "guest:drop.kind" => Member::DropKind,
            "guest:drop.count" => Member::DropCount,
            "guest:drop.dropped_by" => Member::DropBy,
            "guest:carrier.held" => Member::Held,
            "guest:carrier.take" => Member::Take,
            "guest:carrier.drop" => Member::PutDown,
            "guest:container.put" => Member::Put,
            "guest:container.put_or_drop" => Member::PutOrDrop,
            "guest:face" => Member::Face,
            "guest:play" => Member::Play,
            "Brain.activity" => Member::Activity,
            "Brain.target" => Member::Target,
            "Brain.keep_awake" => Member::KeepAwake,
            "Brain.style" => Member::Style,
            "Brain.set_style" => Member::SetStyle,
            _ => return None,
        })
    }

    /// The glue's name; for a memory, with the shape of its value.
    pub fn name(self, shape: &str) -> String {
        let base = match self {
            Member::Recall => "brain.recall",
            Member::Remember => "brain.remember",
            Member::Forget => "brain.forget",
            Member::DropKind => "drop.kind",
            Member::DropCount => "drop.count",
            Member::DropBy => "drop.dropped_by",
            Member::Held => "carrier.held",
            Member::Take => "carrier.take",
            Member::PutDown => "carrier.drop",
            Member::Put => "container.put",
            Member::PutOrDrop => "container.put_or_drop",
            Member::Face => "face",
            Member::Play => "play",
            Member::Activity => "brain.activity",
            Member::Target => "brain.target",
            Member::KeepAwake => "brain.keep_awake",
            Member::RaiseEvent => "brain.raise_event",
            Member::Style => "brain.style",
            Member::SetStyle => "brain.set_style",
        };
        match self {
            Member::Recall | Member::Remember => format!("patina.host.{base}.{shape}"),
            _ => format!("patina.host.{base}"),
        }
    }
}

/// A memory value's shape, from its flat values: `entity`, `place`, `int`,
/// `number` or `flag`.
pub fn shape_of(vals: &[ValTy]) -> &'static str {
    match vals {
        [ValTy::I64, ValTy::I64] => "entity",
        [ValTy::F64, ValTy::F64, ValTy::F64] => "place",
        [ValTy::I64] => "int",
        [ValTy::F64] => "number",
        _ => "flag",
    }
}

/// The shape of a memory whose kind declares `t`, when the values alone don't
/// say it: a tick (`tick`: a time, as a number is) and a list of up to `n`
/// entities (`list<n>`) [creatures-1].
pub fn declared_shape(t: &patina_sema::brains::MemoryType) -> Option<String> {
    use patina_sema::brains::MemoryType as M;
    match t {
        M::Tick => Some("tick".to_string()),
        M::EntityList(n) => Some(format!("list{n}")),
        M::Tag => Some("tag".to_string()),
        _ => None,
    }
}

/// The most entities a list memory of `shape` holds.
fn list_max(shape: &str) -> Option<u32> {
    shape.strip_prefix("list")?.parse().ok()
}

/// The flat values of a memory value of `shape`.
fn shape_vals(shape: &str) -> Vec<ValTy> {
    if list_max(shape).is_some() {
        return vec![ValTy::I32, ValTy::I32];
    }
    match shape {
        "tick" => vec![ValTy::F64],
        "tag" => vec![ValTy::I32, ValTy::I32],
        "entity" => vec![ValTy::I64, ValTy::I64],
        "place" => vec![ValTy::F64; 3],
        "int" => vec![ValTy::I64],
        "number" => vec![ValTy::F64],
        _ => vec![ValTy::I32],
    }
}

fn put_varint(b: &mut FnBuilder, q: Local, v: Operand) {
    let next = b.call_fn(VARINT_WRITE, vec![l(q), v], &[ValTy::I32])[0];
    b.assign(q, Expr::Op(l(next)));
}

fn put_u8(b: &mut FnBuilder, q: Local, v: Operand) {
    b.store(MemTy::U8, l(q), 0, v);
    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(1)));
}

/// An `f64` written as the `f32` nearest it.
fn put_f32(b: &mut FnBuilder, q: Local, x: Local) {
    let bits = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(x));
    b.store(MemTy::I32, l(q), 0, l(bits));
    b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(4)));
}

/// The `manifold:tag` registry: what a tag memory's id is a dense id of.
const TAG_REGISTRY: &str = "manifold:tag";

/// A tag's key as Patina spells it (`ns:tag/a/b`), copied as the host spells it
/// (`ns:a.b`): `tag/` after the colon left out, each later `/` a `.`.
fn tag_to_host(b: &mut FnBuilder, key: Local, len: Local) -> (Local, Local) {
    let out = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(len), i32c(1)],
        &[ValTy::I32],
    )[0];
    let (i, o) = (
        b.set(ValTy::I32, Expr::Op(i32c(0))),
        b.set(ValTy::I32, Expr::Op(i32c(0))),
    );
    let colon_seen = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(len));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(key), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        let ch = b.set(ValTy::I32, Expr::Op(l(c)));
        let colon = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b':')));
        let first = b.un(UnOp::Eqz, ValTy::I32, l(colon_seen));
        let first_colon = b.bin32(BinOp::And, l(colon), l(first));
        b.if_(l(first_colon), |b| {
            b.assign(colon_seen, Expr::Op(i32c(1)));
            // `tag/` right after it is the kind, not the key.
            let rest = b.bin32(BinOp::Sub, l(len), l(i));
            let room = b.bin32(BinOp::GeS, l(rest), i32c(4));
            b.if_(l(room), |b| {
                let next = b.bin32(BinOp::Add, l(key), l(i));
                let w = b.load(MemTy::I32, l(next), 0);
                let is = b.bin32(BinOp::Eq, l(w), i32c(i32::from_le_bytes(*b"tag/")));
                b.if_(l(is), |b| {
                    b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(4)));
                });
            });
        });
        let slash = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b'/')));
        let after = b.bin32(BinOp::And, l(slash), l(colon_seen));
        b.if_(l(after), |b| b.assign(ch, Expr::Op(i32c(i32::from(b'.')))));
        let dst = b.bin32(BinOp::Add, l(out), l(o));
        b.store(MemTy::U8, l(dst), 0, l(ch));
        b.assign(o, Expr::Bin(BinOp::Add, ValTy::I32, l(o), i32c(1)));
        b.emit(Inst::Br(0));
    });
    (out, o)
}

/// A tag's key as the host spells it (`ns:a.b`), copied as Patina spells it
/// (`ns:tag/a/b`): `tag/` after the colon, each later `.` a `/`.
fn tag_from_host(b: &mut FnBuilder, key: Local, len: Local) -> (Local, Local) {
    let room = b.bin32(BinOp::Add, l(len), i32c(4));
    let out = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(room), i32c(1)],
        &[ValTy::I32],
    )[0];
    let (i, o) = (
        b.set(ValTy::I32, Expr::Op(i32c(0))),
        b.set(ValTy::I32, Expr::Op(i32c(0))),
    );
    let colon_seen = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(len));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(key), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        let ch = b.set(ValTy::I32, Expr::Op(l(c)));
        let dot = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b'.')));
        let after = b.bin32(BinOp::And, l(dot), l(colon_seen));
        b.if_(l(after), |b| b.assign(ch, Expr::Op(i32c(i32::from(b'/')))));
        let dst = b.bin32(BinOp::Add, l(out), l(o));
        b.store(MemTy::U8, l(dst), 0, l(ch));
        b.assign(o, Expr::Bin(BinOp::Add, ValTy::I32, l(o), i32c(1)));
        let colon = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b':')));
        let first = b.un(UnOp::Eqz, ValTy::I32, l(colon_seen));
        let first_colon = b.bin32(BinOp::And, l(colon), l(first));
        b.if_(l(first_colon), |b| {
            b.assign(colon_seen, Expr::Op(i32c(1)));
            let dst = b.bin32(BinOp::Add, l(out), l(o));
            b.store(MemTy::I32, l(dst), 0, i32c(i32::from_le_bytes(*b"tag/")));
            b.assign(o, Expr::Bin(BinOp::Add, ValTy::I32, l(o), i32c(4)));
        });
        b.emit(Inst::Br(0));
    });
    (out, o)
}

impl Glue<'_> {
    fn brain_if(&self) -> String {
        format!("manifold:entity/brain@{}", self.resolved.version)
    }

    /// Call `func` of `iface` with `args` and an answer area, failing the run in
    /// the engine's words (`what` first) when it refuses. Gives the area and where
    /// the answer's payload is in it.
    fn creature_call(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        iface: &str,
        func: &str,
        args: Vec<Operand>,
        what: &str,
    ) -> Result<(Local, u32), String> {
        let (callee, sig) = self.import(m, iface, func)?;
        let ret = self.types.result_of(iface, func)?;
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = args;
        args.push(l(rp));
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(b, m, &ret, rp, what)?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        Ok((rp, po))
    }

    /// A brain's style is the engine's to set and read (`brain_style`, creatures
    /// E1): a mod that names one isn't built against an engine without it.
    fn brain_styles(&self) -> Result<(), String> {
        if self.bundle.description.features.get("brain_style") == Some(&true) {
            return Ok(());
        }
        Err("this engine has no styles a script sets on a brain (`brain_style`, creatures E1): `brain.style` isn't built against it".into())
    }

    /// The lasting id of the drop with handle `handle`, which the creature carries.
    /// A drop with none fails the run in words: a made-up id would compare wrong
    /// with nothing to say why.
    fn carried_id(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        handle: Local,
    ) -> Result<Local, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (ref_of, sig) = self.import(m, &entity_if, "ref-of")?;
        let ret = self.types.result_of(&entity_if, "ref-of")?;
        let (rpo, ok, _) = self.types.result_payload(&ret)?;
        let (ropo, entity_ref) = self
            .types
            .option_payload(&ok.ok_or("ref-of gives nothing")?)?;
        let (id_off, _) = self.types.field(&entity_ref, "id")?;
        let rr = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(rr)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: ref_of,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rr), 0);
        let some = b.load(MemTy::U8, l(rr), rpo);
        let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
        let has = b.bin32(BinOp::And, l(ok), l(some));
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        let (wp, wl) = Self::text(m, NO_LASTING_ID);
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![wp.clone(), wl.clone()], &[]);
        });
        Ok(b.load(MemTy::I64, l(rr), rpo + ropo + id_off))
    }

    /// Whether the entity with handle `handle` has a lasting id, and the id (0 with
    /// none): an entity that is gone has none.
    fn ref_id_or_none(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        handle: Local,
    ) -> Result<(Local, Local), String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (ref_of, sig) = self.import(m, &entity_if, "ref-of")?;
        let ret = self.types.result_of(&entity_if, "ref-of")?;
        let (rpo, ok, _) = self.types.result_payload(&ret)?;
        let (ropo, entity_ref) = self
            .types
            .option_payload(&ok.ok_or("ref-of gives nothing")?)?;
        let (id_off, _) = self.types.field(&entity_ref, "id")?;
        let rr = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(rr)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: ref_of,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rr), 0);
        let some = b.load(MemTy::U8, l(rr), rpo);
        let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
        let has = b.bin32(BinOp::And, l(ok), l(some));
        let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
        b.if_(l(has), |b| {
            let x = b.load(MemTy::I64, l(rr), rpo + ropo + id_off);
            b.assign(id, Expr::Op(l(x)));
        });
        Ok((has, id))
    }

    /// The entity of the placed thing with lasting id `id` now: its handle, or the
    /// run fails saying it is gone.
    fn placed_entity(&self, m: &mut Module, b: &mut FnBuilder, id: Local) -> Result<Local, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (resolve, sig) = self.import(m, &entity_if, "resolve-id")?;
        let ret = self.types.result_of(&entity_if, "resolve-id")?;
        let (rpo, rok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&rok.ok_or("resolve-id gives nothing")?)?;
        let rr = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(id), l(rr)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        let bad = b.load(MemTy::U8, l(rr), 0);
        let some = b.load(MemTy::U8, l(rr), rpo);
        let ok = b.un(UnOp::Eqz, ValTy::I32, l(bad));
        let live = b.bin32(BinOp::And, l(ok), l(some));
        let gone = b.un(UnOp::Eqz, ValTy::I32, l(live));
        let (wp, wl) = Self::text(
            m,
            "the container its setting points at is gone, or not loaded",
        );
        b.if_(l(gone), |b| {
            b.call_fn(FAIL_HERE, vec![wp.clone(), wl.clone()], &[]);
        });
        Ok(b.load(MemTy::I64, l(rr), rpo + opt_po))
    }

    /// The glue behind one of the creature's members; a memory's for values of
    /// `shape`.
    pub fn creature_fn(
        &self,
        m: &mut Module,
        member: Member,
        shape: &str,
    ) -> Result<Function, String> {
        let entity = [ValTy::I64, ValTy::I64];
        let key = [ValTy::I32, ValTy::I32];
        let stack = [ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64];
        let brain = self.brain_if();
        let amounts = self.amounts_if();
        Ok(match member {
            Member::Recall => {
                let mut results = vec![ValTy::I32];
                results.extend(shape_vals(shape));
                let mut b = FnBuilder::new(member.name(shape), [entity, key].concat(), results);
                let (agent, kp, kl) = (b.param(0), b.param(2), b.param(3));
                let (rp, po) = self.creature_call(
                    m,
                    &mut b,
                    &brain,
                    "recall",
                    vec![l(agent), l(kp), l(kl)],
                    "the creature's memory was not read",
                )?;
                // A tick is read against the play clock now.
                let time = format!("manifold:world/world-time@{}", self.resolved.version);
                let clock = if shape == "tick" {
                    Some((
                        self.import(m, &time, "tick")?.0,
                        self.import(m, &time, "tick-rate")?.0,
                    ))
                } else {
                    None
                };
                let list = list_max(shape);
                // A tag's id is turned back into its key [engine E2].
                let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
                let tag_key = if shape == "tag" {
                    let (callee, sig) = self.import(m, &entity_if, "asset-key")?;
                    let ret = self.types.result_of(&entity_if, "asset-key")?;
                    let (po, ok, _) = self.types.result_payload(&ret)?;
                    let (some_po, _) = self
                        .types
                        .option_payload(&ok.ok_or("asset-key gives nothing")?)?;
                    let size = self.types.size(&ret).max(16);
                    Some((callee, sig, po, some_po, size, Self::text(m, TAG_REGISTRY)))
                } else {
                    None
                };
                // `option<list<u8>>`: whether it remembers, then the bytes.
                let some = b.load(MemTy::U8, l(rp), po);
                let p = b.load(MemTy::I32, l(rp), po + 4);
                let vals: Vec<Local> = shape_vals(shape)
                    .into_iter()
                    .map(|t| b.set(t, Expr::Op(crate::tasks::zero_op(t))))
                    .collect();
                let has = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let mut failure: Result<(), String> = Ok(());
                b.if_(l(some), |b| {
                    let q = b.set(ValTy::I32, Expr::Op(l(p)));
                    let tag = crate::codec::read_varint32(b, q);
                    let want = match shape {
                        "entity" => 6,
                        "place" => 5,
                        "int" => 1,
                        "number" => 3,
                        "tick" => 2,
                        "tag" => 4,
                        _ if list.is_some() => 7,
                        _ => 0,
                    };
                    let is = b.bin32(BinOp::Eq, l(tag), i32c(want));
                    b.if_(l(is), |b| {
                        b.assign(has, Expr::Op(i32c(1)));
                        match shape {
                            _ if list.is_some() => {
                                // Its entities, each in a row as a list of
                                // entities has them: handle, lasting id, and an
                                // offer it doesn't read.
                                let n = crate::codec::read_varint32(b, q);
                                let size =
                                    b.bin32(BinOp::Mul, l(n), i32c(patina_ir::ENTITY_BYTES as i32));
                                let rows = b.call_fn(
                                    patina_ir::runtime::ALLOC,
                                    vec![l(size), i32c(8)],
                                    &[ValTy::I32],
                                )[0];
                                let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
                                let row = b.set(ValTy::I32, Expr::Op(l(rows)));
                                b.loop_(|b| {
                                    let done = b.bin32(BinOp::GeS, l(i), l(n));
                                    b.emit(Inst::BrIf(l(done), 1));
                                    let h = crate::codec::read_varint(b, q);
                                    let id = crate::codec::read_varint(b, q);
                                    b.store(MemTy::I64, l(row), 0, l(h));
                                    b.store(MemTy::I64, l(row), 8, l(id));
                                    b.store(MemTy::I64, l(row), 16, i64c(0));
                                    b.assign(
                                        row,
                                        Expr::Bin(
                                            BinOp::Add,
                                            ValTy::I32,
                                            l(row),
                                            i32c(patina_ir::ENTITY_BYTES as i32),
                                        ),
                                    );
                                    b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                                    b.emit(Inst::Br(0));
                                });
                                b.assign(vals[0], Expr::Op(l(rows)));
                                b.assign(vals[1], Expr::Op(l(n)));
                            }
                            "tick" => {
                                // How long ago, on the play clock.
                                let t = crate::codec::read_varint(b, q);
                                let (tick, rate) = clock.clone().expect("the clock's imports");
                                let now = b.call(tick, vec![], &[ValTy::I64])[0];
                                let r = b.call(rate, vec![], &[ValTy::I32])[0];
                                let ago = b.bin64(BinOp::Sub, l(now), l(t));
                                let agof = b.un(UnOp::I64ToF64, ValTy::I64, l(ago));
                                let r64 = b.un(UnOp::ExtendU, ValTy::I32, l(r));
                                let rf = b.un(UnOp::I64ToF64, ValTy::I64, l(r64));
                                b.assign(
                                    vals[0],
                                    Expr::Bin(BinOp::DivS, ValTy::F64, l(agof), l(rf)),
                                );
                            }
                            "entity" => {
                                let h = crate::codec::read_varint(b, q);
                                let id = crate::codec::read_varint(b, q);
                                b.assign(vals[0], Expr::Op(l(h)));
                                b.assign(vals[1], Expr::Op(l(id)));
                            }
                            "tag" => {
                                // Its id, as its key: none when this world has no
                                // tag of that id.
                                let (callee, sig, po, some_po, size, (reg, reg_len)) =
                                    tag_key.clone().expect("the tag's imports");
                                let id = crate::codec::read_varint32(b, q);
                                let rp = Self::alloc(b, size, 8);
                                let args = vec![reg, reg_len, l(id), l(rp)];
                                if let Err(e) = self.checked_read(&sig, &args, b) {
                                    failure = Err(e);
                                }
                                b.emit(Inst::Call {
                                    callee,
                                    args,
                                    results: vec![],
                                });
                                let failed = b.load(MemTy::U8, l(rp), 0);
                                let some = b.load(MemTy::U8, l(rp), po);
                                let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                                let found = b.bin32(BinOp::And, l(ok), l(some));
                                b.assign(has, Expr::Op(l(found)));
                                b.if_(l(found), |b| {
                                    let p = b.load(MemTy::I32, l(rp), po + some_po);
                                    let n = b.load(MemTy::I32, l(rp), po + some_po + 4);
                                    let (kp, kl) = tag_from_host(b, p, n);
                                    b.assign(vals[0], Expr::Op(l(kp)));
                                    b.assign(vals[1], Expr::Op(l(kl)));
                                });
                            }
                            "place" => {
                                for (k, v) in vals.iter().enumerate() {
                                    let bits = b.load(MemTy::I32, l(q), 4 * k as u32);
                                    b.assign(*v, Expr::Un(UnOp::F32BitsToF64, ValTy::I32, l(bits)));
                                }
                            }
                            "int" => {
                                let z = crate::codec::read_varint(b, q);
                                // Zigzag: (z >> 1) ^ -(z & 1).
                                let half = b.bin64(BinOp::ShrU, l(z), i64c(1));
                                let low = b.bin64(BinOp::And, l(z), i64c(1));
                                let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
                                b.assign(
                                    vals[0],
                                    Expr::Bin(BinOp::Xor, ValTy::I64, l(half), l(neg)),
                                );
                            }
                            "number" => {
                                let bits = b.load(MemTy::I32, l(q), 0);
                                b.assign(
                                    vals[0],
                                    Expr::Un(UnOp::F32BitsToF64, ValTy::I32, l(bits)),
                                );
                            }
                            _ => {
                                let v = b.load(MemTy::U8, l(q), 0);
                                b.assign(vals[0], Expr::Op(l(v)));
                            }
                        }
                    });
                });
                failure?;
                let mut out = vec![l(has)];
                out.extend(vals.iter().map(|v| l(*v)));
                b.ret(out);
                b.finish()
            }
            Member::Remember => {
                let mut params = [entity, key].concat();
                params.extend(shape_vals(shape));
                params.extend([ValTy::I32, ValTy::F64]);
                let n = params.len();
                let mut b = FnBuilder::new(member.name(shape), params, vec![]);
                let (agent, kp, kl) = (b.param(0), b.param(2), b.param(3));
                let (has_for, secs) = (b.param(n - 2), b.param(n - 1));
                // The value, a postcard `MemoryValue`.
                let list = list_max(shape);
                let time = format!("manifold:world/world-time@{}", self.resolved.version);
                let size = match list {
                    // Its tag and count, and two varints an entity.
                    Some(max) => 8 + 20 * max,
                    None => 32,
                };
                let buf = Self::alloc(&mut b, size, 8);
                let q = b.set(ValTy::I32, Expr::Op(l(buf)));
                match shape {
                    _ if list.is_some() => {
                        let max = list.unwrap_or(0);
                        let (rows, n) = (b.param(4), b.param(5));
                        let over = b.bin32(BinOp::GtS, l(n), i32c(max as i32));
                        let (wp, wl) = Self::text(
                            m,
                            &format!(
                                "the memory holds at most {max} entities, and this list has more"
                            ),
                        );
                        b.if_(l(over), |b| {
                            b.call_fn(FAIL_HERE, vec![wp.clone(), wl.clone()], &[]);
                        });
                        put_u8(&mut b, q, i32c(7));
                        let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                        put_varint(&mut b, q, l(n64));
                        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
                        let row = b.set(ValTy::I32, Expr::Op(l(rows)));
                        b.loop_(|b| {
                            let done = b.bin32(BinOp::GeS, l(i), l(n));
                            b.emit(Inst::BrIf(l(done), 1));
                            let h = b.load(MemTy::I64, l(row), 0);
                            let id = b.load(MemTy::I64, l(row), 8);
                            put_varint(b, q, l(h));
                            put_varint(b, q, l(id));
                            b.assign(
                                row,
                                Expr::Bin(
                                    BinOp::Add,
                                    ValTy::I32,
                                    l(row),
                                    i32c(patina_ir::ENTITY_BYTES as i32),
                                ),
                            );
                            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                            b.emit(Inst::Br(0));
                        });
                    }
                    "tick" => {
                        // How long ago, on the play clock: the tick that many
                        // ticks before now, the world's first at the earliest.
                        let ago = b.param(4);
                        let (tick, _) = self.import(m, &time, "tick")?;
                        let (rate, _) = self.import(m, &time, "tick-rate")?;
                        let now = b.call(tick, vec![], &[ValTy::I64])[0];
                        let r = b.call(rate, vec![], &[ValTy::I32])[0];
                        let r64 = b.un(UnOp::ExtendU, ValTy::I32, l(r));
                        let rf = b.un(UnOp::I64ToF64, ValTy::I64, l(r64));
                        let x = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(ago), l(rf)));
                        let half = b.set(
                            ValTy::F64,
                            Expr::Bin(BinOp::Add, ValTy::F64, l(x), Operand::F64(0.5f64.to_bits())),
                        );
                        let whole = b.un(UnOp::FFloor, ValTy::F64, l(half));
                        let t = b.un(UnOp::F64ToI64, ValTy::F64, l(whole));
                        let at = b.set(ValTy::I64, Expr::Bin(BinOp::Sub, ValTy::I64, l(now), l(t)));
                        let early = b.bin64(BinOp::LtS, l(at), i64c(0));
                        b.if_(l(early), |b| b.assign(at, Expr::Op(i64c(0))));
                        put_u8(&mut b, q, i32c(2));
                        put_varint(&mut b, q, l(at));
                    }
                    "entity" => {
                        let (h, id) = (b.param(4), b.param(5));
                        put_u8(&mut b, q, i32c(6));
                        put_varint(&mut b, q, l(h));
                        put_varint(&mut b, q, l(id));
                    }
                    "tag" => {
                        // Its key, as the host's tag's dense id [engine E2].
                        let (tp, tl) = (b.param(4), b.param(5));
                        let (hp, hl) = tag_to_host(&mut b, tp, tl);
                        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
                        let (callee, sig) = self.import(m, &entity_if, "asset-id")?;
                        let ret = self.types.result_of(&entity_if, "asset-id")?;
                        let (po, ok, _) = self.types.result_payload(&ret)?;
                        let (some_po, _) = self
                            .types
                            .option_payload(&ok.ok_or("`entity.asset-id` gives nothing")?)?;
                        let (reg, reg_len) = Self::text(m, TAG_REGISTRY);
                        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                        let args = vec![reg, reg_len, l(hp), l(hl), l(rp)];
                        self.checked_read(&sig, &args, &b)?;
                        b.emit(Inst::Call {
                            callee,
                            args,
                            results: vec![],
                        });
                        self.refuse_unless_ok(&mut b, m, &ret, rp, "the tag was not looked up")?;
                        let some = b.load(MemTy::U8, l(rp), po);
                        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                        let (wp, wl) = Self::text(m, "the tag isn't declared in this world");
                        b.if_(l(none), |b| {
                            b.call_fn(FAIL_HERE, vec![wp.clone(), wl.clone()], &[]);
                        });
                        let id = b.load(MemTy::I32, l(rp), po + some_po);
                        let id64 = b.un(UnOp::ExtendU, ValTy::I32, l(id));
                        put_u8(&mut b, q, i32c(4));
                        put_varint(&mut b, q, l(id64));
                    }
                    "place" => {
                        put_u8(&mut b, q, i32c(5));
                        for k in 0..3 {
                            let x = b.param(4 + k);
                            put_f32(&mut b, q, x);
                        }
                    }
                    "int" => {
                        put_u8(&mut b, q, i32c(1));
                        let x = b.param(4);
                        let dbl = b.bin64(BinOp::Shl, l(x), i64c(1));
                        let sign = b.bin64(BinOp::ShrS, l(x), i64c(63));
                        let z = b.bin64(BinOp::Xor, l(dbl), l(sign));
                        put_varint(&mut b, q, l(z));
                    }
                    "number" => {
                        let x = b.param(4);
                        put_u8(&mut b, q, i32c(3));
                        put_f32(&mut b, q, x);
                    }
                    _ => {
                        let x = b.param(4);
                        put_u8(&mut b, q, i32c(0));
                        put_u8(&mut b, q, l(x));
                    }
                }
                let len = b.bin32(BinOp::Sub, l(q), l(buf));
                // `for:`, in ticks at the world's rate.
                let (rate, _) = self.import(m, &time, "tick-rate")?;
                let r = b.call(rate, vec![], &[ValTy::I32])[0];
                let r64 = b.un(UnOp::ExtendU, ValTy::I32, l(r));
                let rf = b.un(UnOp::I64ToF64, ValTy::I64, l(r64));
                let ticks = b.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::Mul, ValTy::F64, l(secs), l(rf)),
                );
                let t = b.un(UnOp::F64ToI64, ValTy::F64, l(ticks));
                let t32 = b.un(UnOp::Wrap, ValTy::I64, l(t));
                self.creature_call(
                    m,
                    &mut b,
                    &brain,
                    "remember",
                    vec![l(agent), l(kp), l(kl), l(buf), l(len), l(has_for), l(t32)],
                    "the creature couldn't remember it",
                )?;
                b.ret(vec![]);
                b.finish()
            }
            Member::Forget => {
                let mut b = FnBuilder::new(member.name(shape), [entity, key].concat(), vec![]);
                let (agent, kp, kl) = (b.param(0), b.param(2), b.param(3));
                self.creature_call(
                    m,
                    &mut b,
                    &brain,
                    "forget",
                    vec![l(agent), l(kp), l(kl)],
                    "the creature couldn't forget it",
                )?;
                b.ret(vec![]);
                b.finish()
            }
            Member::DropKind | Member::DropCount | Member::DropBy => {
                let results = match member {
                    Member::DropKind => key.to_vec(),
                    Member::DropCount => vec![ValTy::I64],
                    _ => vec![ValTy::I32, ValTy::I64, ValTy::I64],
                };
                let mut b = FnBuilder::new(member.name(shape), entity.to_vec(), results);
                let drop = b.param(0);
                let ret = self.types.result_of(&amounts, "read-drop")?;
                let (_, ok, _) = self.types.result_payload(&ret)?;
                let read = ok.ok_or("read-drop gives nothing")?;
                let (rp, po) = self.creature_call(
                    m,
                    &mut b,
                    &amounts,
                    "read-drop",
                    vec![l(drop)],
                    "the drop was not read",
                )?;
                match member {
                    Member::DropKind => {
                        let (off, _) = self.types.field(&read, "kind")?;
                        let id = b.load(MemTy::I32, l(rp), po + off);
                        let registry = self
                            .resolved
                            .asset_registries
                            .get("item")
                            .cloned()
                            .unwrap_or_else(|| "manifold:item-kind".to_string());
                        let r = b.call_fn(
                            &crate::glue_ext::asset_key_name(&registry),
                            vec![l(id)],
                            &[ValTy::I32, ValTy::I32],
                        );
                        b.ret(vec![l(r[0]), l(r[1])]);
                    }
                    Member::DropCount => {
                        let (off, _) = self.types.field(&read, "count")?;
                        let n = b.load(MemTy::I32, l(rp), po + off);
                        let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                        b.ret(vec![l(n64)]);
                    }
                    _ => {
                        let (off, by) = self.types.field(&read, "dropped-by")?;
                        let (opo, rec) = self.types.option_payload(&by)?;
                        let (eo, _) = self.types.field(&rec, "entity")?;
                        let (io, _) = self.types.field(&rec, "id")?;
                        let some = b.load(MemTy::U8, l(rp), po + off);
                        let h = b.load(MemTy::I64, l(rp), po + off + opo + eo);
                        let id = b.load(MemTy::I64, l(rp), po + off + opo + io);
                        b.ret(vec![l(some), l(h), l(id)]);
                    }
                }
                b.finish()
            }
            Member::Held => {
                let mut b = FnBuilder::new(
                    member.name(shape),
                    entity.to_vec(),
                    vec![ValTy::I32, ValTy::I64, ValTy::I64],
                );
                let agent = b.param(0);
                let (callee, sig) = self.import(m, &brain, "carried")?;
                let ret = self.types.result_of(&brain, "carried")?;
                let (opo, _) = self.types.option_payload(&ret)?;
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(agent), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                let some = b.load(MemTy::U8, l(rp), 0);
                let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                b.if_(l(none), |b| b.ret(vec![i32c(0), i64c(0), i64c(0)]));
                let h = b.load(MemTy::I64, l(rp), opo);
                let id = self.carried_id(m, &mut b, h)?;
                b.ret(vec![i32c(1), l(h), l(id)]);
                b.finish()
            }
            Member::Take => {
                let mut b = FnBuilder::new(member.name(shape), entity.to_vec(), stack.to_vec());
                let agent = b.param(0);
                let words = CallWords {
                    not_permitted: Some("the mod may not take what the creature carries"),
                    ..CallWords::default()
                };
                let held = self.amount_call_with(
                    m,
                    &mut b,
                    "take-carried",
                    vec![l(agent)],
                    Gives::Held,
                    false,
                    &words,
                )?[0];
                let (kind_of, kind_sig) = self.import(m, &amounts, "held-kind")?;
                let kind_ret = self.types.result_of(&amounts, "held-kind")?;
                let (kind_po, _, _) = self.types.result_payload(&kind_ret)?;
                let kp = Self::alloc(&mut b, self.types.size(&kind_ret).max(16), 8);
                let args = vec![l(held), l(kp)];
                self.checked_read(&kind_sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: kind_of,
                    args,
                    results: vec![],
                });
                self.refuse_unless_ok(&mut b, m, &kind_ret, kp, "the stack's kind was not read")?;
                let kind = b.load(MemTy::I32, l(kp), kind_po);
                let kind_len = b.load(MemTy::I32, l(kp), kind_po + 4);
                let n =
                    self.amount_call(m, &mut b, "held-value", vec![l(held)], Gives::Value, false)?
                        [0];
                b.ret(vec![l(held), l(kind), l(kind_len), l(n)]);
                b.finish()
            }
            Member::PutDown => {
                let mut b = FnBuilder::new(member.name(shape), entity.to_vec(), vec![]);
                let agent = b.param(0);
                self.creature_call(
                    m,
                    &mut b,
                    &brain,
                    "put-down",
                    vec![l(agent)],
                    "the creature couldn't let go of what it carries",
                )?;
                b.ret(vec![]);
                b.finish()
            }
            Member::Put | Member::PutOrDrop => {
                let mut params = vec![ValTy::I64];
                params.extend(stack);
                let results = match member {
                    Member::Put => vec![ValTy::I32],
                    _ => vec![],
                };
                let mut b = FnBuilder::new(member.name(shape), params, results);
                let (placed, held) = (b.param(0), b.param(1));
                let handle = self.placed_entity(m, &mut b, placed)?;
                // `GuestInto::Entity`: the container's own container.
                let buf = Self::alloc(&mut b, 64, 8);
                let q = b.set(ValTy::I32, Expr::Op(l(buf)));
                put_varint(&mut b, q, i64c(0));
                put_varint(&mut b, q, l(handle));
                put_varint(&mut b, q, l(placed));
                let len = b.bin32(BinOp::Sub, l(q), l(buf));
                let words = CallWords {
                    no_room: true,
                    not_permitted: Some(
                        "the container doesn't let this mod put items in it (its layout's access list)",
                    ),
                    ..CallWords::default()
                };
                let st = self.amount_call_with(
                    m,
                    &mut b,
                    "place",
                    vec![l(held), l(buf), l(len)],
                    Gives::Nothing,
                    false,
                    &words,
                )?[0];
                if member == Member::Put {
                    b.ret(vec![l(st)]);
                    return Ok(b.finish());
                }
                // No room: on the ground beside it, in its world space.
                let full = b.bin32(BinOp::Ne, l(st), i32c(-1));
                let mut ground = Ok(());
                b.if_(l(full), |b| {
                    ground = self.place_on_ground_at(m, b, handle, held)
                });
                ground?;
                b.ret(vec![]);
                b.finish()
            }
            Member::Face => {
                // The entity op `Face` toward the point, checked at the call and
                // submitted as the mod: a brain task's own face is the task's, let
                // go when it ends (E9); a handler's holds.
                let schemas = &self.bundle.schemas;
                let op = schemas.variant("EntityOp", "Face")?.index;
                let target = schemas.variant("Target", "Entity")?.index;
                let point = schemas.variant("FaceToward", "Point")?.index;
                let mut params = entity.to_vec();
                params.extend([ValTy::F64; 3]);
                let mut b = FnBuilder::new(member.name(shape), params, vec![]);
                let agent = b.param(0);
                let (x, y, z) = (b.param(2), b.param(3), b.param(4));
                // `[u32 length][postcard EntityOp::Face { target, toward, turn_rate }]`.
                let buf = Self::alloc(&mut b, 64, 8);
                let p = b.bin32(BinOp::Add, l(buf), i32c(4));
                let varint = |b: &mut FnBuilder, v: Operand| {
                    let next = b.call_fn(VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
                    b.assign(p, Expr::Op(l(next)));
                };
                varint(&mut b, i64c(i64::from(op)));
                varint(&mut b, i64c(i64::from(target)));
                varint(&mut b, l(agent));
                varint(&mut b, i64c(i64::from(point)));
                for v in [x, y, z] {
                    b.store(MemTy::F64, l(p), 0, l(v));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(8)));
                }
                // No turn rate of its own.
                b.store(MemTy::U8, l(p), 0, i32c(0));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                let total = b.bin32(BinOp::Sub, l(p), l(buf));
                let body = b.bin32(BinOp::Sub, l(total), i32c(4));
                b.store(MemTy::I32, l(buf), 0, l(body));
                b.call_fn(crate::glue_ext::SUBMIT_CHECKED, vec![l(buf), l(total)], &[]);
                b.ret(vec![]);
                b.finish()
            }
            Member::Activity => {
                // `option<string>`: the key's text, as an asset is.
                let mut results = vec![ValTy::I32];
                results.extend(key);
                let mut b = FnBuilder::new(member.name(shape), entity.to_vec(), results);
                let agent = b.param(0);
                let (callee, sig) = self.import(m, &brain, "activity")?;
                let ret = self.types.result_of(&brain, "activity")?;
                let (opo, _) = self.types.option_payload(&ret)?;
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(agent), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                let some = b.load(MemTy::U8, l(rp), 0);
                let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0), i32c(0)]));
                let p = b.load(MemTy::I32, l(rp), opo);
                let n = b.load(MemTy::I32, l(rp), opo + 4);
                b.ret(vec![i32c(1), l(p), l(n)]);
                b.finish()
            }
            Member::Target => {
                let mut b = FnBuilder::new(
                    member.name(shape),
                    entity.to_vec(),
                    vec![ValTy::I32, ValTy::I64, ValTy::I64],
                );
                let agent = b.param(0);
                let (callee, sig) = self.import(m, &brain, "target")?;
                let ret = self.types.result_of(&brain, "target")?;
                let (opo, _) = self.types.option_payload(&ret)?;
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(agent), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                let some = b.load(MemTy::U8, l(rp), 0);
                let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                b.if_(l(none), |b| b.ret(vec![i32c(0), i64c(0), i64c(0)]));
                let h = b.load(MemTy::I64, l(rp), opo);
                let (has, id) = self.ref_id_or_none(m, &mut b, h)?;
                b.ret(vec![l(has), l(h), l(id)]);
                b.finish()
            }
            Member::RaiseEvent => {
                // The emitting entity's lasting id (an `emit`'s subject), and the
                // signal's name as the brain file writes it.
                let mut b = FnBuilder::new(
                    member.name(shape),
                    vec![ValTy::I64, ValTy::I32, ValTy::I32],
                    vec![],
                );
                let (id, np, nl) = (b.param(0), b.param(1), b.param(2));
                let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
                let (resolve, rsig) = self.import(m, &entity_if, "resolve-id")?;
                let rret = self.types.result_of(&entity_if, "resolve-id")?;
                let (rpo, rok, _) = self.types.result_payload(&rret)?;
                let (opt_po, _) = self
                    .types
                    .option_payload(&rok.ok_or("resolve-id gives nothing")?)?;
                let rr = Self::alloc(&mut b, self.types.size(&rret).max(16), 8);
                let args = vec![l(id), l(rr)];
                self.checked_read(&rsig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: resolve,
                    args,
                    results: vec![],
                });
                let bad = b.load(MemTy::U8, l(rr), 0);
                let some = b.load(MemTy::U8, l(rr), rpo);
                let ok = b.un(UnOp::Eqz, ValTy::I32, l(bad));
                let live = b.bin32(BinOp::And, l(ok), l(some));
                let gone = b.un(UnOp::Eqz, ValTy::I32, l(live));
                b.if_(l(gone), |b| b.ret(vec![]));
                let agent = b.load(MemTy::I64, l(rr), rpo + opt_po);
                let (callee, sig) = self.import(m, &brain, "raise-event")?;
                let ret = self.types.result_of(&brain, "raise-event")?;
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(agent), l(np), l(nl), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                // A refusal (an entity with no brain) leaves the run as it was.
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                b.ret(vec![]);
                b.finish()
            }
            Member::Style => {
                // `option<string>`: the style's key, as an asset is.
                self.brain_styles()?;
                let mut results = vec![ValTy::I32];
                results.extend(key);
                let mut b = FnBuilder::new(member.name(shape), entity.to_vec(), results);
                let agent = b.param(0);
                let (callee, sig) = self.import(m, &brain, "style")?;
                let ret = self.types.result_of(&brain, "style")?;
                let (opo, _) = self.types.option_payload(&ret)?;
                let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
                let args = vec![l(agent), l(rp)];
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                let some = b.load(MemTy::U8, l(rp), 0);
                let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                b.if_(l(none), |b| b.ret(vec![i32c(0), i32c(0), i32c(0)]));
                let p = b.load(MemTy::I32, l(rp), opo);
                let n = b.load(MemTy::I32, l(rp), opo + 4);
                b.ret(vec![i32c(1), l(p), l(n)]);
                b.finish()
            }
            Member::SetStyle => {
                // A `BrainStyle?`: whether there is one, then its key.
                self.brain_styles()?;
                let mut b = FnBuilder::new(
                    member.name(shape),
                    [entity.as_slice(), &[ValTy::I32], &key].concat(),
                    vec![],
                );
                let (agent, has, p, n) = (b.param(0), b.param(2), b.param(3), b.param(4));
                self.creature_call(
                    m,
                    &mut b,
                    &brain,
                    "set-style",
                    vec![l(agent), l(has), l(p), l(n)],
                    "the creature's style wasn't set",
                )?;
                b.ret(vec![]);
                b.finish()
            }
            Member::KeepAwake => {
                let mut b = FnBuilder::new(
                    member.name(shape),
                    [entity.as_slice(), &[ValTy::I32]].concat(),
                    vec![],
                );
                let (agent, on) = (b.param(0), b.param(2));
                self.creature_call(
                    m,
                    &mut b,
                    &brain,
                    "set-keep-awake",
                    vec![l(agent), l(on)],
                    "the creature couldn't be kept awake",
                )?;
                b.ret(vec![]);
                b.finish()
            }
            Member::Play => {
                let mut b = FnBuilder::new(member.name(shape), [entity, key].concat(), vec![]);
                let (who, pp, pl) = (b.param(0), b.param(2), b.param(3));
                let pose = format!("manifold:entity/model-pose@{}", self.resolved.version);
                self.creature_call(
                    m,
                    &mut b,
                    &pose,
                    "play",
                    vec![l(who), l(pp), l(pl)],
                    "the play didn't start",
                )?;
                b.ret(vec![]);
                b.finish()
            }
        })
    }

    /// Place held stack `held` on the ground at entity `handle`'s feet, in its
    /// world space (`GuestInto::Ground`): what doesn't fit in a container goes
    /// beside it.
    fn place_on_ground_at(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        handle: Local,
        held: Local,
    ) -> Result<(), String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (read, sig) = self.import(m, &entity_if, "read-entities")?;
        let ret = self.types.result_of(&entity_if, "read-entities")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let handles = Self::alloc(b, 8, 8);
        b.store(MemTy::I64, l(handles), 0, l(handle));
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        // fields: pose (bit 0).
        let args = vec![l(handles), i32c(8), i32c(1), l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(b, m, &ret, rp, "where the container is was not read")?;
        // The rows: a count, a count of world spaces, the spaces (16 bytes
        // each), then each row: a 24-byte header, then its pose (the space's
        // index, then the feet).
        let rows = b.load(MemTy::I32, l(rp), po);
        let count = b.load(MemTy::I32, l(rows), 0);
        let (gp, gl) = Self::text(m, "the container is gone, so nothing can be put beside it");
        let none = b.un(UnOp::Eqz, ValTy::I32, l(count));
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![gp.clone(), gl.clone()], &[]);
        });
        let spaces = b.load(MemTy::I32, l(rows), 4);
        let table = b.bin32(BinOp::Add, l(rows), i32c(8));
        let skip = b.bin32(BinOp::Mul, l(spaces), i32c(16));
        let row = b.bin32(BinOp::Add, l(table), l(skip));
        let ix = b.load(MemTy::I32, l(row), 24);
        let off = b.bin32(BinOp::Mul, l(ix), i32c(16));
        let space = b.bin32(BinOp::Add, l(table), l(off));
        // `GuestInto::Ground { space, at, reserved_for: none, policy: none }`.
        let buf = Self::alloc(b, 64, 8);
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        put_u8(b, q, i32c(2));
        b.emit(Inst::Copy {
            dst: l(q),
            src: l(space),
            len: i32c(16),
        });
        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(16)));
        for k in 0..3u32 {
            let x = b.load(MemTy::F64, l(row), 32 + 8 * k);
            b.store(MemTy::F64, l(q), 0, l(x));
            b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), i32c(8)));
        }
        put_u8(b, q, i32c(0));
        put_u8(b, q, i32c(0));
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let words = CallWords {
            not_permitted: Some("the mod may not put items on the ground here"),
            ..CallWords::default()
        };
        self.amount_call_with(
            m,
            b,
            "place",
            vec![l(held), l(buf), l(len)],
            Gives::Nothing,
            false,
            &words,
        )?;
        Ok(())
    }
}
