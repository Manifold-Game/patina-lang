//! Predicted handlers on Manifold (P2, P3, P5; the script-host-predicted engine
//! spec, as built). One source handler, two machines: `predicted on press(@a)`
//! becomes one function the engine calls through the mod's
//! `manifold:ecs/plugin-calls` export, with a postcard `ReactionCallWire`, on the
//! presser's machine (in the mod's client instance) and on the server for the same
//! input tick. Both run the same code; `server { }` blocks run only where
//! `predicted.server-begin` says so, so the client half is the same function with
//! its server blocks skipped, and both halves decide alike.
//!
//! The entry decodes the call, keeps the press's aim in a state block whose address
//! is a global (`entity.aim` and `aim.trace` read it; a zero global means "not in a
//! predicted run"), loads the frames of the components the handler reaches on the
//! presser's body from the call's bundle (the engine stages what that machine
//! shows), runs the handler, and writes back the parts it changed: on the presser's
//! machine those writes are the prediction (field patches), on the server they are
//! the truth.
//!
//! The state block:
//!
//! | Offset | Value |
//! |---|---|
//! | 0, 8, 16 | the eye, `f64`s |
//! | 24, 32, 40 | the view direction, `f64`s |
//! | 48 | whether this is the server's run (`i32`) |
//! | 52 | how many `server { }` blocks are open (`i32`) |
//! | 56 | the run's frame table, or 0 before the frames open (`i32`) |
//!
//! Glue that calls a host function only the server answers (an asset setting's key,
//! a sound event) asks [`SERVER_SIDE`] first: in a predicted run outside a block
//! such a call fails the run on both machines, so the glue must not make it.

use crate::kinds::ManifoldKinds;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::has_component;
use patina_ir::{BinOp, Expr, Function, GlobalId, Inst, MemTy, Module, Operand, UnOp, ValTy};
use patina_sema::{HandlerSig, UnitSig};

use crate::decls::type_id;
use crate::glue::{Frame, Glue, fill};
use patina_link::codec::{read_varint, read_varint32};

/// `server { }` begins: true on the server, where the block runs; false on the
/// presser's machine, which skips it [P2]. The surface profile names it as the
/// `server` context's `begin`, which lowering calls; this backend provides it.
pub const SERVER_BEGIN: &str = "patina.predicted.server_begin";
/// `server { }` ends: the `server` context's `end`.
pub const SERVER_END: &str = "patina.predicted.server_end";

/// Two host functions a lowering calls as a pair, each its interface and name.
type HostFnPair<'a> = (&'a (String, String), &'a (String, String));

pub const TRACE: &str = "patina.host.trace";
/// `world_trace(from x y z, to x y z, hits) -> Hit?` [items-screens-1].
pub const WORLD_TRACE: &str = "patina.host.world_trace";

/// What a trace gives: whether it hit, the point and distance, the entity, the way
/// the surface faces, and the block's cell [P5].
pub(crate) fn trace_results() -> Vec<ValTy> {
    let mut results = vec![ValTy::I32];
    results.extend([ValTy::F64; 4]);
    results.extend([ValTy::I32, ValTy::I64, ValTy::I64]);
    results.extend([ValTy::F64; 3]);
    results.extend([ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64]);
    // The region it hit, a `HitRegion?`: whether there is one, its key's text and
    // length [P5; the owner's decision 6, 2026-12-04].
    results.extend([ValTy::I32, ValTy::I32, ValTy::I32]);
    results
}
pub const PLAY_CUE: &str = "patina.host.play_cue";
pub const COOLDOWN_READY: &str = "patina.host.cooldown_ready";
pub const START_COOLDOWN: &str = "patina.host.start_cooldown";
pub const ITEM_COOLDOWN_READY: &str = "patina.host.item_cooldown_ready";
pub const START_ITEM_COOLDOWN: &str = "patina.host.start_item_cooldown";
pub const ENTITY_WITHIN: &str = "patina.host.player.entity_within";
/// `patina.predicted.server_side() -> bool`: whether host functions only the server
/// answers may be called here: always outside a predicted run, and inside one only
/// within `server { }`.
pub const SERVER_SIDE: &str = "patina.predicted.server_side";
/// Where a predicted run's state block says whether it is the server's run.
pub(crate) const SERVER_RUN: u32 = 48;
/// Where a predicted run's state block keeps how many `server { }` blocks are open.
pub(crate) const BLOCK_DEPTH: u32 = 52;
/// Where a predicted run's state block keeps its frame table, once the frames are
/// open: what the outermost `server { }` block's opening works on.
const FRAMES: u32 = 56;
/// Where a predicted run's state block counts its own draws (`random` outside
/// `server { }`), from 0 at the run's start [P7].
pub(crate) const DRAWS: u32 = 60;
/// Where a predicted run's state block keeps the call's seed, which its draws
/// mix with their site and count [P7].
pub(crate) const SEED: u32 = 64;
/// A predicted run's state block: the body's position and velocity, then the four
/// words above, then the seed.
const STATE_BYTES: u32 = 72;

/// A predicted handler, ready to link.
pub struct Handler<'a> {
    pub component: usize,
    pub index: usize,
    pub comp: &'a UnitSig,
    pub sig: &'a HandlerSig,
    /// The components a run reaches on the presser's body.
    pub reach: Vec<usize>,
    /// An item's handler: each part's starting bytes ([`crate::item_kinds::item_defaults`]).
    pub item_defaults: Vec<Vec<u8>>,
    /// An item's plain `on press`/`on release`: server code, run in the press's own
    /// reaction on the server alone, inside one server block, for the stack the
    /// reaction names; the presser's machine does nothing [items-1, R8].
    pub server_only: bool,
}

/// A predicted item handler's run: its frame table and frame, its stack's record,
/// the item global before it, and the parts read with the bytes they started from.
pub struct ItemRun {
    ctx: patina_ir::Local,
    frame: patina_ir::Local,
    rec: patina_ir::Local,
    before: patina_ir::Local,
    started: crate::item_kinds::StartedParts,
}

/// The function's name as the engine knows it: `<mod>::<qualified>`.
pub fn function_name(mod_id: &str, sig: &HandlerSig) -> String {
    format!("{mod_id}::{}", sig.qualified)
}

/// The id the engine calls a predicted handler by (`calls::function_id`).
pub fn function_id(mod_id: &str, sig: &HandlerSig) -> u64 {
    type_id(&function_name(mod_id, sig))
}

pub fn entry_name(sig: &HandlerSig) -> String {
    format!("patina.predicted.{}", sig.qualified)
}

impl Glue<'_> {
    fn pred_iface(&self) -> String {
        format!("manifold:entity/predicted@{}", self.resolved.version)
    }

    /// `server-begin` and `server-end` [P2]. A block the host runs is counted in the
    /// run's state block, for [`SERVER_SIDE`].
    pub fn server_block_fns(&self, m: &mut Module) -> Result<Vec<Function>, String> {
        let iface = self.pred_iface();
        let (begin, _) = self.import(m, &iface, "server-begin")?;
        let (end, _) = self.import(m, &iface, "server-end")?;
        let pred = self.pred_global;
        let step = |b: &mut FnBuilder, by: i32| {
            let s = b.set(ValTy::I32, Expr::Op(Operand::Global(pred)));
            b.if_(l(s), |b| {
                let n = b.load(MemTy::I32, l(s), BLOCK_DEPTH);
                let next = b.bin32(BinOp::Add, l(n), i32c(by));
                let under = b.bin32(BinOp::LtS, l(next), i32c(0));
                b.if_(l(under), |b| b.assign(next, Expr::Op(i32c(0))));
                b.store(MemTy::I32, l(s), BLOCK_DEPTH, l(next));
            });
        };
        let mut b = FnBuilder::new(SERVER_BEGIN, vec![], vec![ValTy::I32]);
        let r = b.call(begin, vec![], &[ValTy::I32]);
        b.if_(l(r[0]), |b| {
            step(b, 1);
            // The outermost block of a predicted run, on the server: the run's
            // frames take what only the server's side has.
            let s = b.set(ValTy::I32, Expr::Op(Operand::Global(pred)));
            b.if_(l(s), |b| {
                let n = b.load(MemTy::I32, l(s), BLOCK_DEPTH);
                let outermost = b.bin32(BinOp::Eq, l(n), i32c(1));
                b.if_(l(outermost), |b| {
                    let ctx = b.load(MemTy::I32, l(s), FRAMES);
                    b.call_fn(crate::frames::BLOCK_OPEN, vec![l(ctx)], &[]);
                });
            });
        });
        b.ret(vec![l(r[0])]);
        let begin_fn = b.finish();
        let mut b = FnBuilder::new(SERVER_END, vec![], vec![]);
        // The outermost block of a predicted run closing: what it changed of the
        // server's own parts is written while the block is still open.
        let s = b.set(ValTy::I32, Expr::Op(Operand::Global(pred)));
        b.if_(l(s), |b| {
            let n = b.load(MemTy::I32, l(s), BLOCK_DEPTH);
            let outermost = b.bin32(BinOp::Eq, l(n), i32c(1));
            b.if_(l(outermost), |b| {
                let ctx = b.load(MemTy::I32, l(s), FRAMES);
                b.call_fn(crate::frames::BLOCK_CLOSE, vec![l(ctx)], &[]);
            });
        });
        b.call(end, vec![], &[]);
        step(&mut b, -1);
        b.ret(vec![]);
        Ok(vec![begin_fn, b.finish()])
    }

    /// [`SERVER_SIDE`].
    pub fn server_side_fn(&self) -> Function {
        let mut b = FnBuilder::new(SERVER_SIDE, vec![], vec![ValTy::I32]);
        let s = b.set(ValTy::I32, Expr::Op(Operand::Global(self.pred_global)));
        let out = b.set(ValTy::I32, Expr::Op(i32c(1)));
        b.if_(l(s), |b| {
            let n = b.load(MemTy::I32, l(s), BLOCK_DEPTH);
            let open = b.bin32(BinOp::GtS, l(n), i32c(0));
            b.assign(out, Expr::Op(l(open)));
        });
        b.ret(vec![l(out)]);
        b.finish()
    }

    /// `patina.has.<C>(handle) -> bool`: whether the entity carries component `c`
    /// (its base part), through the bundle of the call or system running.
    pub fn has_fn(&self, frames: &[Frame<'_>], c: usize) -> Function {
        let mut b = FnBuilder::new(
            has_component(&frames[c].component.name),
            vec![ValTy::I64],
            vec![ValTy::I32],
        );
        let who = b.param(0);
        let bundle = l(b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global))));
        let has = self.carries(&mut b, frames, c, bundle, l(who));
        b.ret(vec![l(has)]);
        b.finish()
    }

    /// The functions the prediction lowerings call.
    pub fn predicted_host_fns(
        &self,
        m: &mut Module,
        pred: GlobalId,
        trace: Option<&(String, String)>,
        cue: Option<HostFnPair<'_>>,
        ready: Option<&(String, String)>,
        start: Option<HostFnPair<'_>>,
    ) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        if let Some(func) = trace {
            out.push(self.trace_fn(m, pred, func)?);
        }
        if let Some((local, emit)) = cue {
            out.push(self.play_cue_fn(m, pred, local, emit)?);
        }
        if let Some(func) = ready {
            let (callee, sig) = self.import(m, &func.0, &func.1)?;
            let mut b = FnBuilder::new(
                COOLDOWN_READY,
                vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
                vec![ValTy::I32],
            );
            // The key goes as the script wrote it: the host keeps every key under
            // the calling mod's id (`"recharge"` is `<mod>:recharge`), the one
            // definition of that rule.
            // The entity's own: the presser's in predicted code, any body in
            // server code.
            let args = vec![l(b.param(0)), l(b.param(2)), l(b.param(3))];
            self.checked(&sig, &args, &b)?;
            let r = b.call(callee, args, &[ValTy::I32]);
            b.ret(vec![l(r[0])]);
            out.push(b.finish());
        }
        if let Some((func, rate)) = start {
            let (callee, sig) = self.import(m, &func.0, &func.1)?;
            let (rate_c, _) = self.import(m, &rate.0, &rate.1)?;
            let mut b = FnBuilder::new(
                START_COOLDOWN,
                vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32, ValTy::F64],
                vec![],
            );
            // The time in input ticks at the session's rate, the nearest whole tick:
            // both machines have the same rate, so both count alike.
            // Within what the host takes (a `u32`): a time below zero is no
            // cooldown, never a wrapped count of years.
            let hz = b.call(rate_c, vec![], &[ValTy::I32]);
            let time = l(b.param(4));
            let ticks = patina_link::tasks::ticks(
                &mut b,
                time,
                l(hz[0]),
                patina_link::tasks::Round::Nearest,
                0,
                i64::from(u32::MAX),
            );
            let ticks32 = b.un(UnOp::Wrap, ValTy::I64, l(ticks));
            let args = vec![l(b.param(0)), l(b.param(2)), l(b.param(3)), l(ticks32)];
            self.checked(&sig, &args, &b)?;
            b.call(callee, args, &[]);
            b.ret(vec![]);
            out.push(b.finish());
        }
        Ok(out)
    }

    /// An item's own cooldown on the body it is active on [O6]:
    /// `entity.item_cooldown_ready(key, item:)` ([`ITEM_COOLDOWN_READY`],
    /// `predicted.item-cooldown-ready-of`) and `entity.start_item_cooldown(key,
    /// item:, for:)` ([`START_ITEM_COOLDOWN`], `start-item-cooldown-of`). The
    /// host keeps the time on the item, so it follows the item to its next
    /// holder; the body is the presser's own in predicted code, as a body's
    /// cooldown is. Their parameters: the entity (two values), the key, the
    /// item's id, and the start's time.
    pub fn item_cooldown_fns(
        &self,
        m: &mut Module,
        ready: Option<&(String, String)>,
        start: Option<HostFnPair<'_>>,
    ) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        if let Some(func) = ready {
            let (callee, sig) = self.import(m, &func.0, &func.1)?;
            let mut b = FnBuilder::new(
                ITEM_COOLDOWN_READY,
                vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I64],
                vec![ValTy::I32],
            );
            // The key goes as the script wrote it: the host keeps it under
            // the calling mod's id, as a body's.
            let args = vec![l(b.param(0)), l(b.param(4)), l(b.param(2)), l(b.param(3))];
            self.checked(&sig, &args, &b)?;
            let r = b.call(callee, args, &[ValTy::I32]);
            b.ret(vec![l(r[0])]);
            out.push(b.finish());
        }
        if let Some((func, rate)) = start {
            let (callee, sig) = self.import(m, &func.0, &func.1)?;
            let (rate_c, _) = self.import(m, &rate.0, &rate.1)?;
            let mut b = FnBuilder::new(
                START_ITEM_COOLDOWN,
                vec![
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::I64,
                    ValTy::F64,
                ],
                vec![],
            );
            // The time in ticks at the session's rate, as a body's cooldown
            // counts it.
            let hz = b.call(rate_c, vec![], &[ValTy::I32]);
            let time = l(b.param(5));
            let ticks = patina_link::tasks::ticks(
                &mut b,
                time,
                l(hz[0]),
                patina_link::tasks::Round::Nearest,
                0,
                i64::from(u32::MAX),
            );
            let ticks32 = b.un(UnOp::Wrap, ValTy::I64, l(ticks));
            let args = vec![
                l(b.param(0)),
                l(b.param(4)),
                l(b.param(2)),
                l(b.param(3)),
                l(ticks32),
            ];
            self.checked(&sig, &args, &b)?;
            b.call(callee, args, &[]);
            b.ret(vec![]);
            out.push(b.finish());
        }
        Ok(out)
    }

    /// `entity_within(peer, range) -> Entity?`: what the player's view ray meets
    /// first within the range, as the server played their view (`aim-of`), when
    /// that is an entity.
    pub fn entity_within_fn(
        &self,
        m: &mut Module,
        func: &(String, String),
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let ret = self.types.result_of(&func.0, &func.1)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("aim-of gives nothing on success")?;
        let (opo, hit) = self.types.option_payload(&ok)?;
        let (to, target) = self.types.field(&hit, "target")?;
        let tpo = self.types.variant_payload(&target)?;
        let entity_case = self.types.case(&target, "entity")?;
        let mut b = FnBuilder::new(
            ENTITY_WITHIN,
            vec![ValTy::I64, ValTy::F64],
            vec![ValTy::I32, ValTy::I64, ValTy::I64],
        );
        let none = vec![i32c(0), i64c(0), i64c(0)];
        let range = b.un(UnOp::F64ToF32, ValTy::F64, l(b.param(1)));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(32), 8);
        let args = vec![l(b.param(0)), l(range), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "the player's aim could not be read")?;
        let some = b.load(MemTy::U8, l(rp), po);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| b.ret(none.clone()));
        let at = po + opo + to;
        let case = b.load(MemTy::U8, l(rp), at);
        let is = b.bin32(BinOp::Eq, l(case), i32c(entity_case as i32));
        let not = b.un(UnOp::Eqz, ValTy::I32, l(is));
        b.if_(l(not), |b| b.ret(none.clone()));
        let handle = b.load(MemTy::I64, l(rp), at + tpo);
        let id = b.load(MemTy::I64, l(rp), at + tpo + 8);
        b.ret(vec![i32c(1), l(handle), l(id)]);
        Ok(b.finish())
    }

    /// `trace(within, hits, shape) -> Hit?` from the press's eye along its view,
    /// through `entity.trace`; a postcard `TraceSpecWire` in, the nearest
    /// `TraceHitWire` of the answer out [P5]. `shape` is a `TraceShape`: its case
    /// (`ray` 0, `sphere` 1), then the sphere's radius.
    fn trace_fn(
        &self,
        m: &mut Module,
        pred: GlobalId,
        func: &(String, String),
    ) -> Result<Function, String> {
        // The call's import first, as before the world's trace shared its tail.
        self.import(m, &func.0, &func.1)?;
        let mut b = FnBuilder::new(
            TRACE,
            vec![ValTy::F64, ValTy::I32, ValTy::I32, ValTy::F64],
            trace_results(),
        );
        let (within, hits) = (b.param(0), b.param(1));
        // A ray's radius is 0; a sphere's is its own.
        let radius = b.set(ValTy::F64, Expr::Op(Operand::F64(0)));
        let sphere = b.bin32(BinOp::Eq, l(b.param(2)), i32c(1));
        let r = b.param(3);
        b.if_(l(sphere), |b| b.assign(radius, Expr::Op(l(r))));
        // The checker keeps `aim` to predicted handlers (P0842); a run that reaches
        // it outside one fails, rather than tracing nothing.
        let (outside_words, outside_len) = Self::text(
            m,
            "`aim` is a press's aim: only a predicted handler has one",
        );
        let s = b.set(ValTy::I32, Expr::Op(Operand::Global(pred)));
        let outside = b.un(UnOp::Eqz, ValTy::I32, l(s));
        b.if_(l(outside), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![outside_words, outside_len],
                &[],
            );
        });
        let mut eye = Vec::new();
        let mut to = Vec::new();
        for k in 0..3u32 {
            let e = b.load(MemTy::F64, l(s), 8 * k);
            let d = b.load(MemTy::F64, l(s), 24 + 8 * k);
            let far = b.set(
                ValTy::F64,
                Expr::Bin(BinOp::Mul, ValTy::F64, l(d), l(within)),
            );
            let t = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(e), l(far)));
            eye.push(l(e));
            to.push(l(t));
        }
        self.trace_tail(m, &mut b, func, hits, Some(radius), None, eye, to)?;
        Ok(b.finish())
    }

    /// `world_trace(from x y z, to x y z, hits) -> Hit?`: [`TRACE`]'s call along a
    /// segment the code gives, in the run's world (a block's cell's in block code,
    /// else the default world), in any code: never rewound [P5; items-screens-1].
    pub(crate) fn world_trace_fn(
        &self,
        m: &mut Module,
        func: &(String, String),
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            WORLD_TRACE,
            vec![
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
            ],
            trace_results(),
        );
        let from: Vec<Operand> = (0..3).map(|k| l(b.param(k))).collect();
        let to: Vec<Operand> = (3..6).map(|k| l(b.param(k))).collect();
        let hits = b.param(6);
        let (hi, lo) = self.run_space(m, &mut b);
        self.trace_tail(m, &mut b, func, hits, None, Some((hi, lo)), from, to)?;
        Ok(b.finish())
    }

    /// What [`TRACE`] and [`WORLD_TRACE`] share: the spec (a ray when no `radius`),
    /// the call from `from` to `to` in `space` (the default world when none), and the
    /// nearest hit, returned.
    #[allow(clippy::too_many_arguments)]
    fn trace_tail(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        func: &(String, String),
        hits: patina_ir::Local,
        radius: Option<patina_ir::Local>,
        space: Option<(patina_ir::Local, patina_ir::Local)>,
        from: Vec<Operand>,
        to: Vec<Operand>,
    ) -> Result<(), String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let space_ty = self.types.param_of(&func.0, &func.1, "space")?;
        let space_flat = self.types.flat(&space_ty)?;
        let ret = self.types.result_of(&func.0, &func.1)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("entity.trace gives nothing on success")?;
        let (opo, _) = self.types.option_payload(&ok)?;
        let none: Vec<Operand> = trace_results()
            .iter()
            .map(|t| match t {
                ValTy::F64 => Operand::F64(0),
                ValTy::I64 => i64c(0),
                _ => i32c(0),
            })
            .collect();
        // TraceSpecWire { hits: u8 (0 anything, 1 blocks, 2 entities), radius: f32,
        // max_hits: u8 }; the prelude's `Hits` is blocks, entities, anything.
        let spec = Self::alloc(b, 8, 4);
        let wire = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let is_blocks = b.bin32(BinOp::Eq, l(hits), i32c(0));
        b.if_(l(is_blocks), |b| b.assign(wire, Expr::Op(i32c(1))));
        let is_entities = b.bin32(BinOp::Eq, l(hits), i32c(1));
        b.if_(l(is_entities), |b| b.assign(wire, Expr::Op(i32c(2))));
        b.store(MemTy::U8, l(spec), 0, l(wire));
        // The radius as an `f32`'s four bytes, little-endian as postcard writes it;
        // the engine holds a sphere's to 8 m, and takes one not above 0 as a ray.
        match radius {
            Some(r) => {
                let bits = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(r));
                b.store(MemTy::I32, l(spec), 1, l(bits));
            }
            None => {
                for k in 1..5 {
                    b.store(MemTy::U8, l(spec), k, i32c(0));
                }
            }
        }
        b.store(MemTy::U8, l(spec), 5, i32c(1));
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = match space {
            Some((hi, lo)) => fill(vec![l(hi), l(lo)], &space_flat),
            None => fill(vec![], &space_flat),
        };
        args.extend(from);
        args.extend(to);
        args.extend([l(spec), i32c(6), l(rp)]);
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(b, m, &ret, rp, "the trace was refused")?;
        let some = b.load(MemTy::U8, l(rp), po);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| b.ret(none.clone()));
        let ptr = b.load(MemTy::I32, l(rp), po + opo);
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(b, p);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(count));
        b.if_(l(empty), |b| b.ret(none.clone()));
        // TraceHitWire: point [f64; 3], normal [f32; 3], distance f32, block
        // Option<([i32; 3], u32)>, entity Option<(u64, u64)>, region Option<String>
        // (the region's key, the owner's decision 6).
        let px = b.load(MemTy::F64, l(p), 0);
        let py = b.load(MemTy::F64, l(p), 8);
        let pz = b.load(MemTy::F64, l(p), 16);
        let normal: Vec<Operand> = (0..3)
            .map(|k| {
                let bits = b.load(MemTy::I32, l(p), 24 + 4 * k);
                l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits)))
            })
            .collect();
        let dbits = b.load(MemTy::I32, l(p), 36);
        let dist = b.un(UnOp::F32BitsToF64, ValTy::I32, l(dbits));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(40)));
        // The block's cell, three zigzag varints, then its value (unread).
        let block = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        let cell: Vec<patina_ir::Local> = (0..3)
            .map(|_| b.set(ValTy::I64, Expr::Op(i64c(0))))
            .collect();
        b.if_(l(block), |b| {
            for c in &cell {
                let v = crate::brushes::read_zigzag(b, p);
                b.assign(*c, Expr::Op(l(v)));
            }
            read_varint(b, p);
        });
        let has_entity = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        let (eh, eid) = (
            b.set(ValTy::I64, Expr::Op(i64c(0))),
            b.set(ValTy::I64, Expr::Op(i64c(0))),
        );
        b.if_(l(has_entity), |b| {
            let h = read_varint(b, p);
            let i = read_varint(b, p);
            b.assign(eh, Expr::Op(l(h)));
            b.assign(eid, Expr::Op(l(i)));
        });
        // The region's key: a tag, then its length and bytes, read in place.
        let has_region = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        let (region_at, region_len) = (
            b.set(ValTy::I32, Expr::Op(i32c(0))),
            b.set(ValTy::I32, Expr::Op(i32c(0))),
        );
        b.if_(l(has_region), |b| {
            let len = read_varint32(b, p);
            b.assign(region_at, Expr::Op(l(p)));
            b.assign(region_len, Expr::Op(l(len)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
        });
        let mut out = vec![
            i32c(1),
            l(px),
            l(py),
            l(pz),
            l(dist),
            l(has_entity),
            l(eh),
            l(eid),
        ];
        out.extend(normal);
        out.push(l(block));
        out.extend(cell.iter().map(|c| l(*c)));
        out.extend([l(has_region), l(region_at), l(region_len)]);
        b.ret(out);
        Ok(())
    }

    /// `play_cue(handle, id, key, len, x, y, z)`: in a predicted run outside
    /// `server { }`, a local cue the reaction keeps (played at once on the
    /// presser's machine, sent to the others by the server); anywhere else, a sound
    /// event at the point for the players in its range.
    fn play_cue_fn(
        &self,
        m: &mut Module,
        pred: GlobalId,
        local: &(String, String),
        emit: &(String, String),
    ) -> Result<Function, String> {
        let (play, play_sig) = self.import(m, &local.0, &local.1)?;
        let (emit_c, emit_sig) = self.import(m, &emit.0, &emit.1)?;
        let emission = self.types.param_of(&emit.0, &emit.1, "e")?;
        let ret = self.types.result_of(&emit.0, &emit.1)?;
        let field = |name: &str| -> Result<(wit_parser::Type, Vec<ValTy>), String> {
            let (_, ty) = self.types.field(&emission, name)?;
            let flat = self.types.flat(&ty)?;
            Ok((ty, flat))
        };
        let mut b = FnBuilder::new(
            PLAY_CUE,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
            ],
            vec![],
        );
        let (key, len) = (b.param(2), b.param(3));
        let (x, y, z) = (b.param(4), b.param(5), b.param(6));
        // The player's local cue only where predicted code runs on both machines:
        // in a predicted run, outside `server { }`. Inside a block the engine plays
        // no local cue, so it is the sound event an ordinary handler makes.
        let _ = pred;
        let server_side = b.call_fn(SERVER_SIDE, vec![], &[ValTy::I32])[0];
        let s = b.un(UnOp::Eqz, ValTy::I32, l(server_side));
        let one = Operand::F32(1f32.to_bits());
        let pargs = vec![l(key), l(len), i32c(1), l(x), l(y), l(z), one.clone(), one];
        self.checked(&play_sig, &pargs, &b)?;
        let mut eargs = vec![l(key), l(len)];
        let (_, params) = field("params")?;
        eargs.extend(fill(vec![], &params));
        let (placement, placement_flat) = field("placement")?;
        let at = self.types.case(&placement, "at")?;
        // The point's floats share slots with the entity reference's integers: in
        // a slot both use they travel as bits.
        let mut pv = vec![i32c(at as i32)];
        for (k, v) in [x, y, z].iter().enumerate() {
            match placement_flat.get(k + 1) {
                Some(ValTy::I64) => {
                    let bits = b.un(UnOp::F64Bits, ValTy::F64, l(*v));
                    pv.push(l(bits));
                }
                _ => pv.push(l(*v)),
            }
        }
        eargs.extend(fill(pv, &placement_flat));
        let (audience, audience_flat) = field("audience")?;
        let in_range = self.types.case(&audience, "in-range")?;
        eargs.extend(fill(vec![i32c(in_range as i32)], &audience_flat));
        let (_, range) = field("range")?;
        eargs.extend(fill(vec![], &range));
        let (_, withhold) = field("withhold-from")?;
        eargs.extend(fill(vec![], &withhold));
        let (priority, _) = field("priority")?;
        let normal = self.types.case(&priority, "normal")?;
        eargs.push(i32c(normal as i32));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        eargs.push(l(rp));
        self.checked_read(&emit_sig, &eargs, &b)?;
        b.if_else(
            l(s),
            |b| {
                b.call(play.clone(), pargs.clone(), &[ValTy::I64]);
            },
            |b| {
                b.emit(Inst::Call {
                    callee: emit_c.clone(),
                    args: eargs.clone(),
                    results: vec![],
                });
            },
        );
        let sent = b.un(UnOp::Eqz, ValTy::I32, l(s));
        let mut refusal = Ok(());
        b.if_(l(sent), |b| {
            // A sound past the tick's budget is dropped by design: not a refusal.
            refusal = self.refuse_unless(
                b,
                m,
                &ret,
                rp,
                "the sound was not played",
                &[Self::RATE_LIMITED],
            );
        });
        refusal?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.predicted.<handler>(bundle, args, len)`: decode the
    /// `ReactionCallWire`, keep the aim, load the presser's frames from the call's
    /// bundle, run the handler, write back what it changed (module docs).
    /// A predicted item handler's frame: the `ordinal`th of the presser's active
    /// items carrying the item's component (`amounts.active-with`, answered alike on
    /// both machines), its record at the item global, its frame read from its stack
    /// ([`crate::item_kinds::ReadVia::Predicted`]). One that isn't there fails the run.
    #[allow(clippy::too_many_arguments)]
    fn predicted_item_open(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        frames: &[Frame<'_>],
        h: &Handler<'_>,
        entity: patina_ir::Local,
        id: patina_ir::Local,
        ordinal: patina_ir::Local,
        bundle: patina_ir::Local,
        via: crate::item_kinds::ReadVia,
    ) -> Result<ItemRun, String> {
        use crate::item_kinds::REC_SIZE;
        let fr = &frames[h.component];
        let kind = format!("{}:{}", self.key_ns, crate::decls::snake(&h.comp.name));
        let defaults = &h.item_defaults;
        let list = self.active_with(m, b, &kind, entity)?;
        let n = b.load(MemTy::I32, l(list), 4);
        let missing = b.bin32(BinOp::GeU, l(ordinal), l(n));
        let (why, wlen) = (
            m.data(b"the item pressed for is no longer active".to_vec()),
            40,
        );
        b.if_(l(missing), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(why), i32c(wlen)],
                &[],
            );
        });
        let rec = Self::alloc(b, REC_SIZE, 8);
        for at in (0..REC_SIZE).step_by(8) {
            b.store(MemTy::I64, l(rec), at, i64c(0));
        }
        self.active_item_at(b, list, ordinal, entity, id, rec)?;
        let g = self.item_global(m);
        let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        b.emit(Inst::SetGlobal(g, l(rec)));
        let (ctx, frame, started) = self.item_open(
            m,
            b,
            h.component,
            fr,
            &kind,
            rec,
            entity,
            bundle,
            defaults,
            None,
            via,
        )?;
        Ok(ItemRun {
            ctx,
            frame,
            rec,
            before,
            started,
        })
    }

    /// The parts a predicted item handler changed, written on the server; the item
    /// global as it was.
    fn predicted_item_close(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        frames: &[Frame<'_>],
        h: &Handler<'_>,
        run: ItemRun,
        via: crate::item_kinds::ReadVia,
    ) -> Result<(), String> {
        self.item_close(
            m,
            b,
            frames[h.component].component,
            run.rec,
            run.frame,
            &run.started,
            None,
            via,
        )?;
        let g = self.item_global(m);
        b.emit(Inst::SetGlobal(g, l(run.before)));
        Ok(())
    }

    pub fn predicted_entry(
        &self,
        m: &mut Module,
        pred: GlobalId,
        frames: &[Frame<'_>],
        h: &Handler<'_>,
        rate: &(String, String),
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            entry_name(h.sig),
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (bundle, args) = (b.param(0), b.param(1));
        let s = Self::alloc(&mut b, STATE_BYTES, 8);
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        // ReactionCallWire { input_tick, seq, server, player, entity, item, trigger,
        // seed, position, velocity, on_ground, yaw, pitch, eye, dir }.
        read_varint(&mut b, p);
        read_varint(&mut b, p);
        let server = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        read_varint(&mut b, p);
        let entity = read_varint(&mut b, p);
        let item = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        // For an item target, its ordinal among the presser's active items
        // carrying the item's component [items-1, I-E5].
        let ordinal = h
            .comp
            .is_item()
            .then(|| b.set(ValTy::I32, Expr::Op(i32c(0))));
        b.if_(l(item), |b| {
            if let Some(ordinal) = ordinal {
                let o = b.load(MemTy::U8, l(p), 0);
                b.assign(ordinal, Expr::Op(l(o)));
            }
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)))
        });
        let trigger = read_varint32(&mut b, p);
        let held = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let release = b.bin32(BinOp::Eq, l(trigger), i32c(1));
        b.if_(l(release), |b| {
            let v = read_varint(b, p);
            b.assign(held, Expr::Op(l(v)));
        });
        // A motion's end: the engine's reasons 0 to 7, a motion's own `8 + case`;
        // both name a `MotionEnd` case [P4].
        let why = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let ended = b.bin32(BinOp::Eq, l(trigger), i32c(2));
        b.if_(l(ended), |b| {
            let r = read_varint32(b, p);
            b.assign(why, Expr::Op(l(r)));
            let own = b.bin32(
                BinOp::GeU,
                l(why),
                i32c(i32::from(crate::motion::OWN_REASONS)),
            );
            b.if_(l(own), |b| {
                b.assign(
                    why,
                    Expr::Bin(
                        BinOp::Sub,
                        ValTy::I32,
                        l(why),
                        i32c(i32::from(crate::motion::OWN_REASONS)),
                    ),
                )
            });
        });
        // The call's seed, which `random` in the run draws from [P7].
        let seed = read_varint(&mut b, p);
        // position [f64; 3], velocity [f32; 3], on_ground, yaw f32, pitch f32.
        b.assign(
            p,
            Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(24 + 12 + 1 + 4 + 4)),
        );
        for k in 0..3u32 {
            let e = b.load(MemTy::F64, l(p), 8 * k);
            b.store(MemTy::F64, l(s), 8 * k, l(e));
        }
        for k in 0..3u32 {
            let bits = b.load(MemTy::I32, l(p), 24 + 4 * k);
            let d = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
            b.store(MemTy::F64, l(s), 24 + 8 * k, l(d));
        }
        b.store(MemTy::I32, l(s), SERVER_RUN, l(server));
        b.store(MemTy::I32, l(s), BLOCK_DEPTH, i32c(0));
        b.store(MemTy::I32, l(s), FRAMES, i32c(0));
        // Only a mod whose code draws keeps the seed and the count: in another,
        // nothing reads them [P7; rung 12].
        if m.function(crate::world::RANDOM).is_some() {
            b.store(MemTy::I32, l(s), DRAWS, i32c(0));
            b.store(MemTy::I64, l(s), SEED, l(seed));
        }
        b.emit(Inst::SetGlobal(pred, l(s)));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);

        // The body's lasting id, which `emit`, `start` and amounts act on: only the
        // server knows it, so the server's run asks, in a server block of its own.
        // On the player's machine it stays 0, where nothing can use it (all three
        // are the server's, and the checker keeps them inside `server { }`).
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (ref_of, ref_sig) = self.import(m, &entity_if, "ref-of")?;
        let ref_ret = self.types.result_of(&entity_if, "ref-of")?;
        let (rpo, ref_ok, _) = self.types.result_payload(&ref_ret)?;
        let (ropo, entity_ref) = self
            .types
            .option_payload(&ref_ok.ok_or("ref-of gives nothing")?)?;
        let (id_off, _) = self.types.field(&entity_ref, "id")?;
        let no_id = "the server has no lasting id for this entity";
        let (wp, wl) = (m.data(no_id.as_bytes().to_vec()), no_id.len() as i32);
        let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let rr = Self::alloc(&mut b, self.types.size(&ref_ret).max(16), 8);
        let ref_args = vec![l(entity), l(rr)];
        self.checked_read(&ref_sig, &ref_args, &b)?;
        let on_server = b.call_fn(SERVER_BEGIN, vec![], &[ValTy::I32])[0];
        b.if_(l(on_server), |b| {
            b.emit(Inst::Call {
                callee: ref_of,
                args: ref_args,
                results: vec![],
            });
            let failed = b.load(MemTy::U8, l(rr), 0);
            let some = b.load(MemTy::U8, l(rr), rpo);
            let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
            let bad = b.bin32(BinOp::Or, l(failed), l(none));
            b.if_(l(bad), |b| {
                b.call_fn(
                    crate::glue_ext::FAIL_HERE,
                    vec![Operand::Data(wp), i32c(wl)],
                    &[],
                );
            });
            let found = b.load(MemTy::I64, l(rr), rpo + ropo + id_off);
            b.assign(id, Expr::Op(l(found)));
            b.call_fn(SERVER_END, vec![], &[]);
        });

        // A press is its presser's run: on the server, its edits act as them, and on
        // the player's machine nothing edits [B6; the owner's Q35, 2026-12-05].
        let acting = match self.acts {
            true => {
                let g = self.actor_global(m);
                let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
                let on_server = b.call_fn(SERVER_BEGIN, vec![], &[ValTy::I32])[0];
                b.if_(l(on_server), |b| {
                    let r = b.call_fn(
                        crate::glue::FIND_PLAYER,
                        vec![l(entity)],
                        &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
                    );
                    Self::run_player_to(g, b, l(r[0]), [l(r[1]), l(r[2]), l(r[3])]);
                    b.call_fn(SERVER_END, vec![], &[]);
                });
                Some((g, before))
            }
            false => None,
        };

        // An item's plain press: on the server alone, the whole handler in one server
        // block, its stack read and written as the server's [items-1, R8].
        if h.server_only {
            use crate::item_kinds::ReadVia;
            let ordinal = ordinal.ok_or("a press relayed in its reaction is an item's")?;
            let on_server = b.call_fn(SERVER_BEGIN, vec![], &[ValTy::I32])[0];
            let mut failure = Ok(());
            b.if_(l(on_server), |b| {
                let run = match self.predicted_item_open(
                    m,
                    b,
                    frames,
                    h,
                    entity,
                    id,
                    ordinal,
                    bundle,
                    ReadVia::Drafts,
                ) {
                    Ok(run) => run,
                    Err(e) => {
                        failure = Err(e);
                        return;
                    }
                };
                let mut call_args = vec![l(run.ctx), l(entity), l(id)];
                // `on release(@a, held: time)`: the ticks held, as a time.
                if h.sig.params.len() == 1 {
                    match self.held_secs(m, b, held, rate) {
                        Ok(secs) => call_args.push(l(secs)),
                        Err(e) => failure = Err(e),
                    }
                }
                b.call_fn(&h.sig.qualified, call_args, &[]);
                if let Err(e) = self.predicted_item_close(m, b, frames, h, run, ReadVia::Drafts) {
                    failure = Err(e);
                }
                b.call_fn(SERVER_END, vec![], &[]);
            });
            failure?;
            if let Some((g, before)) = acting {
                b.emit(Inst::SetGlobal(g, l(before)));
            }
            b.emit(Inst::SetGlobal(pred, i32c(0)));
            b.ret(vec![]);
            return Ok(b.finish());
        }

        // An item's handler runs for the stack of the active item the call names: its
        // frame from that stack, written back on the server [items-1, I-E5]. The
        // run's frame table stays out of the state block: a server block opens no
        // body frame for it.
        let item_run = match ordinal {
            Some(ordinal) => Some(self.predicted_item_open(
                m,
                &mut b,
                frames,
                h,
                entity,
                id,
                ordinal,
                bundle,
                crate::item_kinds::ReadVia::Predicted,
            )?),
            None => None,
        };
        let ctx = match &item_run {
            Some(run) => run.ctx,
            None => {
                let ctx = self.open_frames(&mut b, frames, &h.reach, l(bundle), l(entity));
                b.store(MemTy::I32, l(s), FRAMES, l(ctx));
                ctx
            }
        };
        let mut call_args = vec![l(ctx), l(entity), l(id)];
        // `on entity.motion.ended(why:)`: the reason.
        if h.sig.event == "entity.motion.ended" {
            if h.sig.params.len() == 1 {
                call_args.push(l(why));
            }
        // `on release(@a, held: time)`: the ticks held, as a time.
        } else if h.sig.params.len() == 1 {
            let secs = self.held_secs(m, &mut b, held, rate)?;
            call_args.push(l(secs));
        }
        b.call_fn(&h.sig.qualified, call_args, &[]);
        match item_run {
            Some(run) => self.predicted_item_close(
                m,
                &mut b,
                frames,
                h,
                run,
                crate::item_kinds::ReadVia::Predicted,
            )?,
            None => Self::flush_frames(&mut b, ctx),
        }
        if let Some((g, before)) = acting {
            b.emit(Inst::SetGlobal(g, l(before)));
        }
        b.emit(Inst::SetGlobal(pred, i32c(0)));
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// The `held` ticks of a release, as a time at the session's rate.
    fn held_secs(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        held: patina_ir::Local,
        rate: &(String, String),
    ) -> Result<patina_ir::Local, String> {
        let (rate_c, _) = self.import(m, &rate.0, &rate.1)?;
        let hz = b.call(rate_c, vec![], &[ValTy::I32]);
        let hz64 = b.un(UnOp::ExtendU, ValTy::I32, l(hz[0]));
        let hzf = b.un(UnOp::I64ToF64, ValTy::I64, l(hz64));
        let n = b.un(UnOp::I64ToF64, ValTy::I64, l(held));
        Ok(b.set(ValTy::F64, Expr::Bin(BinOp::DivS, ValTy::F64, l(n), l(hzf))))
    }
}
