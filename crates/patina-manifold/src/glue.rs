//! The glue between Manifold and a Patina module, as PIR: the exports the engine
//! calls, the declared handler system that takes entity events and runs each in its
//! own nested run, the dispatch that loads a run's components into their frames, and
//! the lowering of host instructions (bindings and faults) onto the host's imports
//! through the canonical ABI.

use std::collections::BTreeSet;

use patina_host::schema::{Payload, Prim, Ty as STy};
use patina_host::{HostBundle, Value};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{FrameLayout, Stored, stored};
use patina_ir::lower::ctx_offset;
use patina_ir::{
    BinOp, Callee, Export, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
    runtime,
};
use patina_sema::{ComponentSig, Const, HandlerSig, Ty};
use patina_wasm::abi::{self, CoreSig, Types};
use wit_parser::Resolve;

use crate::bindings::{Lowering, Resolved};
use crate::codec::{self, Skips, read_varint, read_varint32};
use crate::decls::{Part, type_id};

pub const SYSTEM_ENTITY: &str = "entity_events";
const FIND_PLAYER: &str = "patina.host.find_player";
const TELL: &str = "patina.host.player.tell";
const FAULT: &str = "patina.host.fault";
const INVENTORY_HAS: &str = "patina.host.inventory.has";
const TURN_PART: &str = "patina.host.part.turn";
const PLAY_SOUND: &str = "patina.host.entity.play_sound";
pub(crate) const POST: &str = "patina.rt.post";

pub struct Glue<'a> {
    pub bundle: &'a HostBundle,
    pub types: Types<'a>,
    pub resolved: &'a Resolved,
    pub mod_id: &'a str,
    /// The global the handler system keeps its bundle handle in, for calls on
    /// other entities.
    pub bundle_global: patina_ir::GlobalId,
    /// The mod's amount types, by index (`#i` in PIR).
    pub amounts: Vec<String>,
    /// The handler system logs the entity ops the apply pass refused.
    pub logs_refusals: bool,
    /// The global holding a predicted run's state block (0 outside one).
    pub pred_global: patina_ir::GlobalId,
}

/// What [`Glue::lower_host`] found the module uses.
#[derive(Default)]
pub struct Used {
    pub amounts: bool,
    pub emit: bool,
    pub runs: bool,
    pub submit: bool,
    pub fail: bool,
    pub fault: bool,
}

/// A part a run may change, as read: for [`Glue::write_back`].
pub struct Old {
    frame: Local,
    part: Part,
    has: Local,
    ptr: Local,
    len: Local,
}

/// Which event a dispatch handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DispatchEvent {
    Use,
    Touch,
    /// A script event of the mod, by its full key (`patina-door:hinge.opened`).
    Script(String),
}

/// A component's frame: its parts and layout.
pub struct Frame<'a> {
    pub component: &'a ComponentSig,
    pub parts: Vec<Part>,
    pub layout: FrameLayout,
}

/// One component's `use` handlers, ready to dispatch: the one for players and the one
/// for anything, each with its cost label, and the components a run reaches (the
/// component first, then what it needs).
pub struct UseDispatch<'a> {
    pub component: usize,
    pub event: DispatchEvent,
    pub player: Option<(&'a HandlerSig, u32)>,
    pub other: Option<(&'a HandlerSig, u32)>,
    pub reach: Vec<usize>,
}

fn zero(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => i32c(0),
        ValTy::I64 => i64c(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

/// `values` then zeros, to fill the flat slots `slots`.
pub(crate) fn fill(values: Vec<Operand>, slots: &[ValTy]) -> Vec<Operand> {
    let n = values.len();
    let mut out = values;
    out.extend(slots[n.min(slots.len())..].iter().map(|t| zero(*t)));
    out
}

impl<'a> Glue<'a> {
    pub fn new(
        bundle: &'a HostBundle,
        resolve: &'a Resolve,
        resolved: &'a Resolved,
        mod_id: &'a str,
        bundle_global: patina_ir::GlobalId,
        amounts: Vec<String>,
    ) -> Self {
        Glue {
            bundle,
            types: Types::new(resolve),
            resolved,
            mod_id,
            bundle_global,
            amounts,
            logs_refusals: false,
            pred_global: bundle_global,
        }
    }

    fn iface(&self, name: &str) -> String {
        format!("{name}@{}", self.resolved.version)
    }

    pub(crate) fn import(
        &self,
        m: &mut Module,
        iface: &str,
        func: &str,
    ) -> Result<(Callee, CoreSig), String> {
        let sig = abi::import_sig(self.types.resolve, iface, func)?;
        m.import(sig.import());
        Ok((
            Callee::Import {
                module: sig.module.clone(),
                name: sig.name.clone(),
            },
            sig,
        ))
    }

    /// Check a call's flattened arguments against the host's core signature: a
    /// changed host function is a build error naming it, never a broken module.
    pub(crate) fn checked(
        &self,
        sig: &CoreSig,
        args: &[Operand],
        b: &FnBuilder,
    ) -> Result<(), String> {
        if sig.indirect_params {
            return Err(format!(
                "the host's {}#{} takes its arguments in memory, which this compiler does not pass yet",
                sig.module, sig.name
            ));
        }
        if args.len() != sig.params.len() {
            return Err(format!(
                "the host's {}#{} takes {} core values; this compiler passes {} (update the Manifold backend)",
                sig.module,
                sig.name,
                sig.params.len(),
                args.len()
            ));
        }
        for (a, want) in args.iter().zip(&sig.params) {
            let have = match a {
                Operand::Local(x) => b.f.ty_of(*x),
                Operand::I64(_) => ValTy::I64,
                Operand::F64(_) => ValTy::F64,
                Operand::F32(_) => ValTy::F32,
                _ => ValTy::I32,
            };
            if have != *want {
                return Err(format!(
                    "{}#{}: a {have:?} where the host takes {want:?}",
                    sig.module, sig.name
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn alloc(b: &mut FnBuilder, size: u32, align: i32) -> Local {
        b.call_fn(
            runtime::ALLOC,
            vec![i32c(size as i32), i32c(align)],
            &[ValTy::I32],
        )[0]
    }

    // ---- host bindings ---------------------------------------------------------------

    /// `patina.host.inventory.has(handle, id, key, len) -> bool`: whether any container
    /// the entity carries holds an item of kind `key`.
    fn inventory_has(
        &self,
        m: &mut Module,
        containers_of: &(String, String),
        count: &(String, String),
    ) -> Result<Function, String> {
        let (of_callee, of_sig) = self.import(m, &containers_of.0, &containers_of.1)?;
        let (count_callee, count_sig) = self.import(m, &count.0, &count.1)?;
        let list = self.types.result_of(&containers_of.0, &containers_of.1)?;
        let elem = self.types.list_element(&list)?;
        let elem_size = self.types.size(&elem);
        let (host_off, host_ty) = self.types.field(&elem, "host")?;
        let entity_case = self.types.case(&host_ty, "entity")?;
        let host_po = self.types.variant_payload(&host_ty)?;
        let host_flat = self.types.flat(&host_ty)?;
        let (bag_off, bag_ty) = self.types.field(&elem, "bag")?;
        let (bag_po, _) = self.types.option_payload(&bag_ty)?;
        let (part_off, part_ty) = self.types.field(&elem, "partition")?;
        let (part_po, part_inner) = self.types.option_payload(&part_ty)?;
        let (hi_off, _) = self.types.field(&part_inner, "high")?;
        let (lo_off, _) = self.types.field(&part_inner, "low")?;
        let count_ret = self.types.result_of(&count.0, &count.1)?;
        let (count_po, _, _) = self.types.result_payload(&count_ret)?;

        let mut b = FnBuilder::new(
            INVENTORY_HAS,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (handle, id, key, len) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let rp = Self::alloc(&mut b, 8, 4);
        let args = vec![l(handle), l(id), l(rp)];
        self.checked(&of_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: of_callee,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(rp), 0);
        let n = b.load(MemTy::I32, l(rp), 4);
        let cr = Self::alloc(&mut b, self.types.size(&count_ret).max(16), 8);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut failure = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(elem_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let disc = b.load(MemTy::U8, l(e), host_off);
            let is_entity = b.bin32(BinOp::Eq, l(disc), i32c(entity_case as i32));
            b.if_(l(is_entity), |b| {
                let ent = b.load(MemTy::I64, l(e), host_off + host_po);
                let eid = b.load(MemTy::I64, l(e), host_off + host_po + 8);
                let bag_has = b.load(MemTy::U8, l(e), bag_off);
                let bag = b.load(MemTy::I64, l(e), bag_off + bag_po);
                let part_has = b.load(MemTy::U8, l(e), part_off);
                let hi = b.load(MemTy::I64, l(e), part_off + part_po + hi_off);
                let lo = b.load(MemTy::I64, l(e), part_off + part_po + lo_off);
                let mut args = fill(vec![i32c(entity_case as i32), l(ent), l(eid)], &host_flat);
                args.extend([
                    l(bag_has),
                    l(bag),
                    l(part_has),
                    l(hi),
                    l(lo),
                    l(key),
                    l(len),
                    l(cr),
                ]);
                if let Err(e) = self.checked(&count_sig, &args, b) {
                    failure = Err(e);
                }
                b.emit(Inst::Call {
                    callee: count_callee.clone(),
                    args,
                    results: vec![],
                });
                let failed = b.load(MemTy::U8, l(cr), 0);
                let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                b.if_(l(ok), |b| {
                    let c = b.load(MemTy::I64, l(cr), count_po);
                    let some = b.bin64(BinOp::Ne, l(c), i64c(0));
                    b.if_(l(some), |b| b.ret(vec![i32c(1)]));
                });
            });
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![i32c(0)]);
        Ok(b.finish())
    }

    /// `patina.host.part.turn(handle, id, part, len, axis, to, over, ease)`: an entity
    /// op `TurnPart` (`to` in radians, `over` in seconds, made ticks at the world's
    /// rate), submitted as the mod. The op is journaled: a failed run turns nothing.
    #[allow(clippy::too_many_arguments)]
    fn turn_part(
        &self,
        m: &mut Module,
        submit: &(String, String),
        tick_rate: &(String, String),
        op: u32,
        target_entity: u32,
        rotate: u32,
        eases: &[u32],
    ) -> Result<Function, String> {
        let _ = submit;
        let (rate_callee, rate_sig) = self.import(m, &tick_rate.0, &tick_rate.1)?;
        let ease_table = m.data(eases.iter().map(|e| *e as u8).collect::<Vec<u8>>());

        let mut b = FnBuilder::new(
            TURN_PART,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
            ],
            vec![],
        );
        let (handle, name, len, axis, to, over, ease) = (
            b.param(0),
            b.param(2),
            b.param(3),
            b.param(4),
            b.param(5),
            b.param(6),
            b.param(7),
        );
        // The time in ticks at the world's rate, rounded, within a `u16`.
        self.checked(&rate_sig, &[], &b)?;
        let rate = b.call(rate_callee, vec![], &[ValTy::I32])[0];
        let rate64 = b.un(UnOp::ExtendU, ValTy::I32, l(rate));
        let ratef = b.un(UnOp::I64ToF64, ValTy::I64, l(rate64));
        let ticksf = b.set(
            ValTy::F64,
            Expr::Bin(BinOp::Mul, ValTy::F64, l(over), l(ratef)),
        );
        let rounded = b.set(
            ValTy::F64,
            Expr::Bin(
                BinOp::Add,
                ValTy::F64,
                l(ticksf),
                Operand::F64(0.5f64.to_bits()),
            ),
        );
        let ticks = b.un(UnOp::F64ToI64, ValTy::F64, l(rounded));
        let neg = b.bin64(BinOp::LtS, l(ticks), i64c(0));
        b.if_(l(neg), |b| b.assign(ticks, Expr::Op(i64c(0))));
        let big = b.bin64(BinOp::GtS, l(ticks), i64c(i64::from(u16::MAX)));
        b.if_(l(big), |b| {
            b.assign(ticks, Expr::Op(i64c(i64::from(u16::MAX))))
        });

        // `[u32 length][postcard EntityOp::TurnPart]`.
        let room = b.bin32(BinOp::Add, l(len), i32c(64));
        let buf = b.call_fn(runtime::ALLOC, vec![l(room), i32c(4)], &[ValTy::I32])[0];
        let p = b.bin32(BinOp::Add, l(buf), i32c(4));
        let varint = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(codec::VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(next)));
        };
        varint(&mut b, i64c(i64::from(op)));
        varint(&mut b, i64c(i64::from(target_entity)));
        varint(&mut b, l(handle));
        let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        varint(&mut b, l(len64));
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(name),
            len: l(len),
        });
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)));
        varint(&mut b, i64c(i64::from(rotate)));
        // The axis in the part's own frame: yaw (0, 1, 0), pitch (1, 0, 0), roll
        // (0, 0, 1), by the prelude's `Axis` cases in order.
        const ONE: i32 = 0x3f80_0000;
        for case in [1, 0, 2] {
            let is = b.bin32(BinOp::Eq, l(axis), i32c(case));
            let bits = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.if_(l(is), |b| b.assign(bits, Expr::Op(i32c(ONE))));
            b.store(MemTy::I32, l(p), 0, l(bits));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
        }
        let to32 = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(to));
        b.store(MemTy::I32, l(p), 0, l(to32));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
        varint(&mut b, l(ticks));
        let ease_at = b.bin32(BinOp::Add, Operand::Data(ease_table), l(ease));
        let engine_ease = b.load(MemTy::U8, l(ease_at), 0);
        let engine_ease64 = b.un(UnOp::ExtendU, ValTy::I32, l(engine_ease));
        varint(&mut b, l(engine_ease64));
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let body = b.bin32(BinOp::Sub, l(total), i32c(4));
        b.store(MemTy::I32, l(buf), 0, l(body));

        // Checked at the call, then submitted as the mod (a refusal the host can
        // foresee fails the run here).
        b.call_fn(crate::glue_ext::SUBMIT_CHECKED, vec![l(buf), l(total)], &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.host.entity.play_sound(handle, id, key, len)`: a sound event at the
    /// entity, for the players in its range, at normal priority.
    fn play_sound(&self, m: &mut Module, emit: &(String, String)) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &emit.0, &emit.1)?;
        let emission = self.types.param_of(&emit.0, &emit.1, "e")?;
        let ret = self.types.result_of(&emit.0, &emit.1)?;
        let field = |name: &str| -> Result<(wit_parser::Type, Vec<ValTy>), String> {
            let (_, ty) = self.types.field(&emission, name)?;
            let flat = self.types.flat(&ty)?;
            Ok((ty, flat))
        };
        let mut b = FnBuilder::new(
            PLAY_SOUND,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (handle, id, key, len) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let mut args = vec![l(key), l(len)];
        let (_, params) = field("params")?;
        args.extend(fill(vec![], &params));
        let (placement, placement_flat) = field("placement")?;
        let on_entity = self.types.case(&placement, "on-entity")?;
        args.extend(fill(
            vec![i32c(on_entity as i32), l(handle), l(id)],
            &placement_flat,
        ));
        let (audience, audience_flat) = field("audience")?;
        let in_range = self.types.case(&audience, "in-range")?;
        args.extend(fill(vec![i32c(in_range as i32)], &audience_flat));
        let (_, range) = field("range")?;
        args.extend(fill(vec![], &range));
        let (_, withhold) = field("withhold-from")?;
        args.extend(fill(vec![], &withhold));
        let (priority, _) = field("priority")?;
        let normal = self.types.case(&priority, "normal")?;
        args.push(i32c(normal as i32));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        args.push(l(rp));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// Rewrite the host instructions of the module's functions into calls, and add the
    /// functions they call.
    pub fn lower_host(&self, m: &mut Module) -> Result<(), String> {
        let mut needed: BTreeSet<patina_host::BindingId> = BTreeSet::new();
        let mut used = Used::default();
        let mut functions = std::mem::take(&mut m.functions);
        for f in &mut functions {
            let body = std::mem::take(&mut f.body);
            f.body = self.rewrite(body, m, &mut needed, &mut used)?;
        }
        m.functions = functions;
        let add = |m: &mut Module, f: Function| {
            if m.function(&f.name).is_none() {
                m.functions.push(f);
            }
        };
        for binding in needed {
            let f = match &self.resolved.lowerings[&binding] {
                Lowering::Tell { iface, func } => self.tell(m, iface, func)?,
                Lowering::InventoryHas {
                    containers_of,
                    count,
                } => self.inventory_has(m, containers_of, count)?,
                Lowering::TurnPart {
                    submit,
                    tick_rate,
                    op,
                    target_entity,
                    rotate,
                    eases,
                } => {
                    used.submit = true;
                    self.turn_part(m, submit, tick_rate, *op, *target_entity, *rotate, eases)?
                }
                Lowering::PlaySound { emit } => self.play_sound(m, emit)?,
                Lowering::HasTag { func } => {
                    used.fail = true;
                    self.has_tag(m, func)?
                }
                Lowering::Despawn { op, target_entity } => {
                    used.submit = true;
                    self.despawn(*op, *target_entity)
                }
                Lowering::PlayersCount { func } => self.players_count(m, &func.0, &func.1)?,
                Lowering::WorldTell {
                    iface,
                    func,
                    styles,
                } => self.world_tell(m, iface, func, styles)?,
                Lowering::TaskCancel => self.task_cancel(m)?,
                Lowering::ZoneOnlyTeam => {
                    used.fail = true;
                    self.zone_only_team(m)?
                }
                Lowering::EntityWithin { func } => self.entity_within_fn(m, func)?,
                Lowering::Trace { func } => {
                    for f in
                        self.predicted_host_fns(m, self.pred_global, Some(func), None, None, None)?
                    {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::PlayCue { local, emit } => {
                    for f in self.predicted_host_fns(
                        m,
                        self.pred_global,
                        None,
                        Some((local, emit)),
                        None,
                        None,
                    )? {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::CooldownReady { func } => {
                    for f in
                        self.predicted_host_fns(m, self.pred_global, None, None, Some(func), None)?
                    {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::StartCooldown { func, tick_rate } => {
                    for f in self.predicted_host_fns(
                        m,
                        self.pred_global,
                        None,
                        None,
                        None,
                        Some((func, tick_rate)),
                    )? {
                        add(m, f);
                    }
                    continue;
                }
                Lowering::StartMotion {
                    start,
                    released,
                    tick_rate,
                } => {
                    used.fail = true;
                    self.motion_start_fn(m, start, released, tick_rate)?
                }
                Lowering::StopMotion { func } => self.motion_stop_fn(m, func)?,
                Lowering::MakeNoise { func } => self.make_noise_fn(m, func)?,
                _ => continue,
            };
            add(m, f);
        }
        if used.amounts {
            used.fail = true;
            for f in self.amount_fns(m)? {
                add(m, f);
            }
        }
        if used.emit {
            used.fail = true;
            let f = self.emit(m)?;
            add(m, f);
        }
        if used.runs {
            for f in self.runs(m)? {
                add(m, f);
            }
        }
        if used.submit {
            used.fail = true;
            let f = self.submit_checked(m)?;
            add(m, f);
        }
        if used.fail {
            let f = self.fail_here(m)?;
            add(m, f);
        }
        if used.fault {
            let f = self.fault(m)?;
            add(m, f);
        }
        Ok(())
    }

    /// The registry key of the mod's amount type `#i`: `<mod>:<amount_in_snake>`.
    fn amount_key(&self, kind: &str) -> Result<String, String> {
        let i: usize = kind
            .strip_prefix('#')
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("amount `{kind}` is not one of the mod's"))?;
        let name = self
            .amounts
            .get(i)
            .ok_or_else(|| format!("the mod has no amount #{i}"))?;
        Ok(format!("{}:{}", self.mod_id, crate::decls::snake(name)))
    }

    /// Host instructions to calls: bindings to their glue, faults to `failing` then a
    /// trap.
    fn rewrite(
        &self,
        body: Vec<Inst>,
        m: &mut Module,
        needed: &mut BTreeSet<patina_host::BindingId>,
        used: &mut Used,
    ) -> Result<Vec<Inst>, String> {
        let mut out = Vec::with_capacity(body.len());
        for i in body {
            match i {
                Inst::HostCall {
                    binding,
                    args,
                    results,
                } => {
                    let lowering = self
                        .resolved
                        .lowerings
                        .get(&binding)
                        .ok_or_else(|| format!("binding {} has no lowering", binding.0))?;
                    let call = |name: &str, args: Vec<Operand>, results: Vec<Local>| Inst::Call {
                        callee: Callee::Func(name.into()),
                        args,
                        results,
                    };
                    let copy = |out: &mut Vec<Inst>, from: &[Operand], results: &[Local]| {
                        for (r, a) in results.iter().zip(from) {
                            out.push(Inst::Set(*r, Expr::Op(a.clone())));
                        }
                    };
                    match lowering {
                        // A player: peer, durable id, body; then the text.
                        Lowering::Tell { .. } => {
                            needed.insert(binding);
                            let mut a = args[0..3].to_vec();
                            a.extend_from_slice(&args[5..7]);
                            out.push(call(TELL, a, results));
                        }
                        Lowering::Inventory => copy(&mut out, &args[3..5], &results),
                        Lowering::Model | Lowering::Part => copy(&mut out, &args, &results),
                        Lowering::InventoryHas { .. } => {
                            needed.insert(binding);
                            out.push(call(INVENTORY_HAS, args, results));
                        }
                        Lowering::TurnPart { .. } => {
                            needed.insert(binding);
                            // The part: entity, id, name; then axis, to, over, ease.
                            let mut a = vec![args[0].clone(), args[1].clone()];
                            a.extend_from_slice(&args[2..]);
                            out.push(call(TURN_PART, a, results));
                        }
                        Lowering::PlaySound { .. } => {
                            needed.insert(binding);
                            out.push(call(PLAY_SOUND, args, results));
                        }
                        Lowering::HasTag { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::HAS_TAG, args, results));
                        }
                        Lowering::Despawn { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::glue_ext::DESPAWN, args, results));
                        }
                        Lowering::Unit => {}
                        Lowering::PlayersCount { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::tasks::PLAYERS_COUNT, vec![], results));
                        }
                        Lowering::WorldTell { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::tasks::WORLD_TELL, args, results));
                        }
                        Lowering::TaskCancel => {
                            needed.insert(binding);
                            out.push(call(crate::tasks::TASK_CANCEL, args, results));
                        }
                        Lowering::ZoneOnlyTeam => {
                            needed.insert(binding);
                            out.push(call(crate::tasks::ZONE_ONLY_TEAM, args, results));
                        }
                        // The press's aim is the predicted run's: nothing to carry.
                        Lowering::Aim => {}
                        // A player: peer, durable id, body; then the range.
                        Lowering::EntityWithin { .. } => {
                            needed.insert(binding);
                            out.push(call(
                                crate::predicted::ENTITY_WITHIN,
                                vec![args[0].clone(), args[5].clone()],
                                results,
                            ));
                        }
                        Lowering::Trace { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::TRACE, args, results));
                        }
                        // A hit is its point, its distance and its `Entity?`.
                        Lowering::HitPoint => copy(&mut out, &args[0..3], &results),
                        Lowering::HitDistance => copy(&mut out, &args[3..4], &results),
                        Lowering::HitEntity => copy(&mut out, &args[4..7], &results),
                        Lowering::PlayCue { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::PLAY_CUE, args, results));
                        }
                        Lowering::CooldownReady { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::COOLDOWN_READY, args, results));
                        }
                        Lowering::StartCooldown { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::predicted::START_COOLDOWN, args, results));
                        }
                        Lowering::StartMotion { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::motion::MOTION_START, args, results));
                        }
                        Lowering::StopMotion { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::motion::MOTION_STOP, args, results));
                        }
                        Lowering::MakeNoise { .. } => {
                            needed.insert(binding);
                            out.push(call(crate::motion::MAKE_NOISE, args, results));
                        }
                        Lowering::Missing => {
                            return Err(format!(
                                "binding {} has no host target and was not lowered as a fault",
                                binding.0
                            ));
                        }
                    }
                }
                Inst::Amount { op, args, results } => {
                    use crate::glue_ext::*;
                    use patina_ir::AmountInst as A;
                    used.amounts = true;
                    let mut text = |s: &str| {
                        let d = m.data(s.as_bytes().to_vec());
                        [Operand::Data(d), i32c(s.len() as i32)]
                    };
                    let (name, args) = match &op {
                        A::Mint { kind } => {
                            let key = self.amount_key(kind)?;
                            let mut a = vec![args[0].clone()];
                            a.extend(text(&key));
                            a.extend_from_slice(&args[1..]);
                            (AMOUNT_MINT, a)
                        }
                        A::Take { component, var }
                        | A::Put { component, var }
                        | A::ValueOf { component, var } => {
                            let key = format!("{}:{}", self.mod_id, crate::decls::snake(component));
                            let mut a = vec![args[0].clone()];
                            a.extend(text(&key));
                            a.extend(text(var));
                            a.extend_from_slice(&args[1..]);
                            let name = match op {
                                A::Take { .. } => AMOUNT_TAKE,
                                A::Put { .. } => AMOUNT_PUT,
                                _ => AMOUNT_VALUE_OF,
                            };
                            (name, a)
                        }
                        A::Split => (AMOUNT_SPLIT, args),
                        A::Merge => (AMOUNT_MERGE, args),
                        A::Burn => (AMOUNT_BURN, args),
                        A::HeldValue => (AMOUNT_HELD_VALUE, args),
                    };
                    out.push(crate::glue_ext::call(name, args, results));
                }
                Inst::Emit {
                    component,
                    event,
                    public,
                    subject,
                } => {
                    used.emit = true;
                    let key = format!("{}.{event}", crate::decls::snake(&component));
                    let d = m.data(key.as_bytes().to_vec());
                    out.push(crate::glue_ext::call(
                        crate::glue_ext::EMIT,
                        vec![
                            subject,
                            Operand::Data(d),
                            i32c(key.len() as i32),
                            i32c(i32::from(public)),
                        ],
                        vec![],
                    ));
                }
                Inst::RunBegin => {
                    used.runs = true;
                    out.push(crate::glue_ext::call(
                        crate::glue_ext::RUN_BEGIN,
                        vec![],
                        vec![],
                    ));
                }
                Inst::RunEnd { ok } => {
                    used.runs = true;
                    out.push(crate::glue_ext::call(
                        crate::glue_ext::RUN_END,
                        vec![ok],
                        vec![],
                    ));
                }
                Inst::Fault {
                    site,
                    reason,
                    subject,
                } => {
                    used.fault = true;
                    let len = reason.len() as i32;
                    let d = m.data(reason.into_bytes());
                    out.push(Inst::Call {
                        callee: Callee::Func(FAULT.into()),
                        args: vec![
                            Operand::Data(d),
                            i32c(len),
                            i32c(site as i32),
                            subject.unwrap_or(i64c(0)),
                        ],
                        results: vec![],
                    });
                    out.push(Inst::Trap);
                }
                Inst::Block(b) => out.push(Inst::Block(self.rewrite(b, m, needed, used)?)),
                Inst::Loop(b) => out.push(Inst::Loop(self.rewrite(b, m, needed, used)?)),
                Inst::If {
                    cond,
                    then,
                    otherwise,
                } => out.push(Inst::If {
                    cond,
                    then: self.rewrite(then, m, needed, used)?,
                    otherwise: self.rewrite(otherwise, m, needed, used)?,
                }),
                other => out.push(other),
            }
        }
        Ok(out)
    }

    /// `patina.host.player.tell(peer, hi, lo, text, len)`: one chat line for one player.
    fn tell(&self, m: &mut Module, iface: &str, func: &str) -> Result<Function, String> {
        let (callee, sig) = self.import(m, iface, func)?;
        // The message's bytes before its text: a `LocalizedText` with the verbatim key
        // and one `text` argument, encoded with an empty text and the length cut off.
        let mut prefix = patina_host::value::encode(
            &self.bundle.schemas,
            &STy::Ref(self.resolved.text_type.clone()),
            &Value::record([
                ("key", Value::str(self.resolved.plain_key.clone())),
                (
                    "args",
                    Value::list([Value::Tuple(vec![
                        Value::str("text"),
                        Value::variant("Str", Value::str("")),
                    ])]),
                ),
            ]),
        )?;
        prefix.pop();
        let prefix_len = prefix.len() as i32;
        let prefix = m.data(prefix);
        let to = self.types.param_of(iface, func, "to")?;
        let player_case = self.types.case(&to, "player")?;
        let ret = self.types.result_of(iface, func)?;
        let ret_size = self.types.size(&ret);

        let mut b = FnBuilder::new(
            TELL,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (hi, lo, ptr, len) = (b.param(1), b.param(2), b.param(3), b.param(4));
        let size = b.bin32(BinOp::Add, l(len), i32c(prefix_len + 5));
        let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(1)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(buf),
            src: Operand::Data(prefix),
            len: i32c(prefix_len),
        });
        let p = b.bin32(BinOp::Add, l(buf), i32c(prefix_len));
        let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        let p = b.call_fn(codec::VARINT_WRITE, vec![l(p), l(len64)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(ptr),
            len: l(len),
        });
        let end = b.bin32(BinOp::Add, l(p), l(len));
        let n = b.bin32(BinOp::Sub, l(end), l(buf));
        let rp = Self::alloc(&mut b, ret_size.max(4), 8);
        // to: player(id), text, style: none, lifetime: none, the return area.
        let mut args = vec![i32c(player_case as i32), l(hi), l(lo), l(buf), l(n)];
        let rest = sig.params.len().saturating_sub(args.len() + 1);
        args.extend(
            sig.params[args.len()..args.len() + rest]
                .iter()
                .map(|t| zero(*t)),
        );
        args.push(l(rp));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.host.fault(reason, len, site, subject)`: say why the run is about to
    /// fail, so the problem carries the reason, the line and the entity.
    fn fault(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:core/diagnostics");
        let (callee, sig) = self.import(m, &iface, "failing")?;
        let at = self.types.param_of(&iface, "failing", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let mut b = FnBuilder::new(
            FAULT,
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
            vec![],
        );
        // reason; at: mapped(site); subject: some(id).
        let mut args = vec![
            l(b.param(0)),
            l(b.param(1)),
            i32c(mapped as i32),
            l(b.param(2)),
        ];
        let fill = sig.params.len().saturating_sub(args.len() + 2);
        args.extend(
            sig.params[args.len()..args.len() + fill]
                .iter()
                .map(|t| zero(*t)),
        );
        args.push(i32c(1));
        args.push(l(b.param(3)));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `find_player(body) -> (found, peer, hi, lo)`: the connected player whose body
    /// is `body`.
    fn find_player(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:entity/entity");
        let (callee, sig) = self.import(m, &iface, "players")?;
        let ret = self.types.result_of(&iface, "players")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let list = ok.ok_or("players returns no list")?;
        let entry = self.types.list_element(&list)?;
        let entry_size = self.types.size(&entry);
        let (player_off, player_ref) = self.types.field(&entry, "player")?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let (body_off, body) = self.types.field(&entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (entity_off, _) = self.types.field(&entity_ref, "entity")?;

        let mut b = FnBuilder::new(
            FIND_PLAYER,
            vec![ValTy::I64],
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let user = b.param(0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        let args = vec![l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let disc = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(disc), |b| b.ret(vec![i32c(0), i64c(0), i64c(0), i64c(0)]));
        let ptr = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            let has_body = b.load(MemTy::U8, l(e), body_off);
            b.if_(l(has_body), |b| {
                let ent = b.load(MemTy::I64, l(e), body_off + body_po + entity_off);
                let same = b.bin64(BinOp::Eq, l(ent), l(user));
                b.if_(l(same), |b| {
                    let peer = b.load(MemTy::I64, l(e), player_off + peer_off);
                    let hi = b.load(MemTy::I64, l(e), player_off + id_off + hi_off);
                    let lo = b.load(MemTy::I64, l(e), player_off + id_off + lo_off);
                    b.ret(vec![i32c(1), l(peer), l(hi), l(lo)]);
                });
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![i32c(0), i64c(0), i64c(0), i64c(0)]);
        Ok(b.finish())
    }

    // ---- the handler system ------------------------------------------------------------

    /// `patina.sys.entity(bundle)`: the declared handler system (script-host-access
    /// §1.1, as built). The engine fills its inbox with the records of the kinds the
    /// declarations name: `HostEvent::Entity` records (a use, a touch) and
    /// `HostEvent::ScriptEvent` records (the mod's own events). Each record is handled
    /// in its own nested run and marked handled there, so a run that fails undoes only
    /// its record, which the engine drops (a strike), and delivers the records after
    /// it again. First, the entity ops the apply pass refused are logged.
    pub fn entity_system(
        &self,
        m: &mut Module,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let host_events = format!("manifold:core/host-events@{v}");
        let journal = format!("manifold:core/journal@{v}");
        let (take, take_sig) = self.import(m, &host_events, "take-events")?;
        let (handled, handled_sig) = self.import(m, &host_events, "handled")?;
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;

        let mut b = FnBuilder::new("patina.sys.entity", vec![ValTy::I32], vec![]);
        let handle = b.param(0);
        b.emit(Inst::SetGlobal(self.bundle_global, l(handle)));
        if self.logs_refusals {
            b.call_fn(crate::glue_ext::LOG_REFUSALS, vec![], &[]);
        }

        // The records waiting for this system.
        let te = Self::alloc(&mut b, 8, 4);
        let args = vec![l(te)];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        self.checked(&handled_sig, &[i32c(1)], &b)?;

        let schemas = &self.bundle.schemas;
        let record = schemas.fields("HostEventRecord")?.to_vec();
        let entity_fields = |name: &str| -> Result<(u32, Vec<patina_host::schema::Field>), String> {
            let v = schemas.variant("EntityEvent", name)?.clone();
            let Payload::Struct(fields) = &v.payload else {
                return Err(format!("`EntityEvent::{name}` carries no fields"));
            };
            Ok((v.index, fields.clone()))
        };
        let (interacted_index, interacted_fields) = entity_fields("Interacted")?;
        let touched = match self.resolved.touch_event {
            Some(_) => Some(entity_fields("Touched")?),
            None => None,
        };
        let script_fields = match self.resolved.script_event {
            Some(_) => {
                let v = schemas.variant("HostEvent", "ScriptEvent")?.clone();
                match &v.payload {
                    Payload::Struct(f) => Some(f.clone()),
                    _ => return Err("`HostEvent::ScriptEvent` carries no fields".into()),
                }
            }
            None => None,
        };
        let keys: Vec<(String, patina_ir::DataId)> = dispatches
            .iter()
            .filter_map(|d| match &d.event {
                DispatchEvent::Script(k) => Some((k.clone(), m.data(k.as_bytes().to_vec()))),
                _ => None,
            })
            .collect();
        let mut skips = Skips::new(schemas);
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.call(begin.clone(), vec![], &[ValTy::I32]);
            for f in &record {
                if f.name != "event" {
                    skips.skip(b, &f.ty, p);
                    continue;
                }
                let at = b.set(ValTy::I32, Expr::Op(l(p)));
                let d = read_varint32(b, p);
                let is_entity = b.bin32(
                    BinOp::Eq,
                    l(d),
                    i32c(self.resolved.entity_record_variant as i32),
                );
                let is_script = match self.resolved.script_event {
                    Some(sv) => b.bin32(BinOp::Eq, l(d), i32c(sv as i32)),
                    None => b.set(ValTy::I32, Expr::Op(i32c(0))),
                };
                let not_entity = b.un(UnOp::Eqz, ValTy::I32, l(is_entity));
                let script_only = b.bin32(BinOp::And, l(not_entity), l(is_script));
                let not_script = b.un(UnOp::Eqz, ValTy::I32, l(is_script));
                let neither = b.bin32(BinOp::And, l(not_entity), l(not_script));
                b.if_(l(is_entity), |b| {
                    // `Entity { event }`: the bytes are a postcard `EntityEvent`.
                    let n = read_varint32(b, p);
                    let end = b.bin32(BinOp::Add, l(p), l(n));
                    let ed = read_varint32(b, p);
                    let is = b.bin32(BinOp::Eq, l(ed), i32c(interacted_index as i32));
                    b.if_(l(is), |b| {
                        if let Err(e) = self.entity_event(
                            b,
                            &interacted_fields,
                            p,
                            handle,
                            dispatches,
                            frames,
                            &mut skips,
                            false,
                        ) {
                            failure = Err(e);
                        }
                    });
                    if let Some((touched_index, fields)) = &touched {
                        let is = b.bin32(BinOp::Eq, l(ed), i32c(*touched_index as i32));
                        b.if_(l(is), |b| {
                            if let Err(e) = self.entity_event(
                                b, fields, p, handle, dispatches, frames, &mut skips, true,
                            ) {
                                failure = Err(e);
                            }
                        });
                    }
                    b.assign(p, Expr::Op(l(end)));
                });
                b.if_(l(script_only), |b| {
                    if let Some(fields) = &script_fields
                        && let Err(e) = self.script_event(
                            b, fields, p, handle, dispatches, frames, &mut skips, &keys,
                        )
                    {
                        failure = Err(e);
                    }
                });
                b.if_(l(neither), |b| {
                    let r = b.call_fn(&codec::skip_name("HostEvent"), vec![l(at)], &[ValTy::I32]);
                    b.assign(p, Expr::Op(l(r[0])));
                });
                skips.wanted.insert("HostEvent".into());
            }
            b.emit(Inst::Call {
                callee: handled.clone(),
                args: vec![i32c(1)],
                results: vec![],
            });
            b.call(commit.clone(), vec![], &[ValTy::I32]);
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        for f in skips.finish()? {
            m.functions.push(f);
        }
        Ok(b.finish())
    }

    /// An entity event's `target`, other entity and kind, read from `fields`: an
    /// `Interacted` (`target`, `user`, `kind`) or a `Touched` (`target`, `by`,
    /// `kind`). A use (a press, or a hold that completed) or a touch that started
    /// goes to every component that handles it.
    #[allow(clippy::too_many_arguments)]
    fn entity_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        touch: bool,
    ) -> Result<(), String> {
        let mut target = None;
        let mut other = None;
        let mut kind = None;
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("target" | "user" | "by", STy::Ref(r)) => {
                    let ref_fields = self.bundle.schemas.fields(r)?;
                    let mut pair = (None, None);
                    for rf in ref_fields {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    let pair = (
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    );
                    if f.name == "target" {
                        target = Some(pair);
                    } else {
                        other = Some(pair);
                    }
                }
                ("kind", STy::Ref(_)) => kind = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(target), Some(other), Some(kind)) = (target, other, kind) else {
            return Err("an entity event lacks its target, other entity or kind".into());
        };
        let fires = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let kinds: Vec<u32> = if touch {
            self.resolved
                .touch_event
                .map(|t| vec![t.3])
                .unwrap_or_default()
        } else {
            self.resolved.use_kinds.clone()
        };
        for k in kinds {
            let is = b.bin32(BinOp::Eq, l(kind), i32c(k as i32));
            b.assign(fires, Expr::Bin(BinOp::Or, ValTy::I32, l(fires), l(is)));
        }
        let want = if touch {
            DispatchEvent::Touch
        } else {
            DispatchEvent::Use
        };
        b.if_(l(fires), |b| {
            for d in dispatches.iter().filter(|d| d.event == want) {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![l(handle), l(target.0), l(target.1), l(other.0), l(other.1)],
                    &[],
                );
            }
        });
        Ok(())
    }

    /// A `ScriptEvent { entity, id, key, args, public }`: to every component that
    /// handles the event of that key, on that entity.
    #[allow(clippy::too_many_arguments)]
    fn script_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        dispatches: &[UseDispatch<'_>],
        frames: &[Frame<'_>],
        skips: &mut Skips<'_>,
        keys: &[(String, patina_ir::DataId)],
    ) -> Result<(), String> {
        let (mut entity, mut id, mut key) = (None, None, None);
        for f in fields {
            match f.name.as_str() {
                "entity" => entity = Some(read_varint(b, p)),
                "id" => id = Some(read_varint(b, p)),
                "key" => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    key = Some((at, n));
                }
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(entity), Some(id), Some((kp, kn))) = (entity, id, key) else {
            return Err("`HostEvent::ScriptEvent` lacks its entity, id or key".into());
        };
        for d in dispatches {
            let DispatchEvent::Script(full) = &d.event else {
                continue;
            };
            let Some((_, data)) = keys.iter().find(|(k, _)| k == full) else {
                continue;
            };
            let data = *data;
            let same = b.call_fn(
                runtime::STR_EQ,
                vec![l(kp), l(kn), Operand::Data(data), i32c(full.len() as i32)],
                &[ValTy::I32],
            );
            b.if_(l(same[0]), |b| {
                b.call_fn(
                    &dispatch_name(&frames[d.component], &d.event),
                    vec![l(handle), l(entity), l(id), i64c(0), i64c(0)],
                    &[],
                );
            });
        }
        Ok(())
    }

    /// Store a constant into a frame slot.
    pub(crate) fn store_const(
        b: &mut FnBuilder,
        m: &mut Module,
        frame: Local,
        offset: u32,
        ty: Ty,
        c: &Const,
    ) {
        match (stored(ty), c) {
            (Stored::I64, Const::Int(n)) => b.store(MemTy::I64, l(frame), offset, i64c(*n)),
            (Stored::F64, Const::Float(bits)) => {
                b.store(MemTy::F64, l(frame), offset, Operand::F64(*bits))
            }
            (Stored::F64, Const::Int(n)) => b.store(
                MemTy::F64,
                l(frame),
                offset,
                Operand::F64((*n as f64).to_bits()),
            ),
            (Stored::I32, Const::Bool(x)) => {
                b.store(MemTy::I32, l(frame), offset, i32c(i32::from(*x)))
            }
            (Stored::I32, Const::Enum(_, case)) => {
                b.store(MemTy::I32, l(frame), offset, i32c(i32::from(*case)))
            }
            (Stored::Bytes, Const::Str(s) | Const::Asset(s) | Const::Part(s)) => {
                let d = m.data(s.as_bytes().to_vec());
                b.store(MemTy::I32, l(frame), offset, Operand::Data(d));
                b.store(MemTy::I32, l(frame), offset + 4, i32c(s.len() as i32));
            }
            _ => {}
        }
    }

    /// Read every part of the components `reach` on entity `target` (the bundle
    /// `bundle`): one return area per part, for [`Self::load_frames`].
    pub(crate) fn read_parts(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        frames: &[Frame<'_>],
        reach: &[usize],
        bundle: Operand,
        target: Local,
    ) -> Result<Vec<Vec<Local>>, String> {
        let bundle_if = format!("manifold:ecs/resource-bundle@{}", self.resolved.version);
        let (read_c, read_sig) = self.import(
            m,
            &bundle_if,
            "[method]resource-bundle-handle.read-entity-component",
        )?;
        let opt = self.types.result_of(
            &bundle_if,
            "[method]resource-bundle-handle.read-entity-component",
        )?;
        let opt_size = self.types.size(&opt).max(4);
        let mut reads = Vec::new();
        for &c in reach {
            let mut rs = Vec::new();
            for part in &frames[c].parts {
                let r = Self::alloc(b, opt_size, 8);
                let args = vec![
                    bundle.clone(),
                    l(target),
                    i64c(type_id(&part.key(self.mod_id)) as i64),
                    l(r),
                ];
                self.checked(&read_sig, &args, b)?;
                b.emit(Inst::Call {
                    callee: read_c.clone(),
                    args,
                    results: vec![],
                });
                rs.push(r);
            }
            reads.push(rs);
        }
        Ok(reads)
    }

    /// Fill a run's frame table from the parts read: each frame starts at its
    /// declared values, then takes what the entity holds. Gives the table and, for
    /// each part code may change, what [`Self::write_back`] needs.
    pub(crate) fn load_frames(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        frames: &[Frame<'_>],
        reach: &[usize],
        reads: &[Vec<Local>],
    ) -> Result<(Local, Vec<Old>), String> {
        let bundle_if = format!("manifold:ecs/resource-bundle@{}", self.resolved.version);
        let opt = self.types.result_of(
            &bundle_if,
            "[method]resource-bundle-handle.read-entity-component",
        )?;
        let (opt_po, _) = self.types.option_payload(&opt)?;
        let ncomp = frames.len() as u32;
        let ctx = Self::alloc(b, (ncomp * 4).max(4), 4);
        // Components the run does not reach have no frame.
        for c in 0..frames.len() {
            b.store(MemTy::I32, l(ctx), ctx_offset(c as u16), i32c(0));
        }
        let mut olds = Vec::new();
        for (k, &c) in reach.iter().enumerate() {
            let fr = &frames[c];
            let frame = Self::alloc(b, fr.layout.size.max(8), 8);
            for (i, var) in fr.component.vars.iter().enumerate() {
                Self::store_const(b, m, frame, fr.layout.var(i).offset, var.ty, &var.init);
            }
            for (i, s) in fr.component.settings.iter().enumerate() {
                Self::store_const(b, m, frame, fr.layout.setting(i).offset, s.ty, &s.init);
            }
            for (part, r) in fr.parts.iter().zip(&reads[k]) {
                if part.vars.is_empty() {
                    continue;
                }
                let has = b.load(MemTy::U8, l(*r), 0);
                let ptr = b.load(MemTy::I32, l(*r), opt_po);
                let len = b.load(MemTy::I32, l(*r), opt_po + 4);
                b.if_(l(has), |b| {
                    b.call_fn(
                        &decode_name(self.mod_id, part),
                        vec![l(ptr), l(len), l(frame)],
                        &[],
                    );
                });
                // Settings are only read.
                if !part.settings {
                    olds.push(Old {
                        frame,
                        part: part.clone(),
                        has,
                        ptr,
                        len,
                    });
                }
            }
            b.store(MemTy::I32, l(ctx), ctx_offset(c as u16), l(frame));
        }
        Ok((ctx, olds))
    }

    /// Write back each part whose value changed.
    pub(crate) fn write_back(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        olds: &[Old],
        bundle: Operand,
        target: Local,
    ) -> Result<(), String> {
        let bundle_if = format!("manifold:ecs/resource-bundle@{}", self.resolved.version);
        let (write_c, write_sig) = self.import(
            m,
            &bundle_if,
            "[method]resource-bundle-handle.write-entity-component",
        )?;
        for o in olds {
            let enc = b.call_fn(
                &encode_name(self.mod_id, &o.part),
                vec![l(o.frame)],
                &[ValTy::I32, ValTy::I32],
            );
            let same = b.call_fn(
                runtime::STR_EQ,
                vec![l(o.ptr), l(o.len), l(enc[0]), l(enc[1])],
                &[ValTy::I32],
            );
            let unchanged = b.bin32(BinOp::And, l(o.has), l(same[0]));
            let changed = b.un(UnOp::Eqz, ValTy::I32, l(unchanged));
            let args = vec![
                bundle.clone(),
                l(target),
                i64c(type_id(&o.part.key(self.mod_id)) as i64),
                l(enc[0]),
                l(enc[1]),
            ];
            self.checked(&write_sig, &args, b)?;
            b.if_(l(changed), |b| {
                b.emit(Inst::Call {
                    callee: write_c.clone(),
                    args,
                    results: vec![],
                });
            });
        }
        Ok(())
    }

    /// Whether entity `who` has every component `with` names (their base parts).
    fn has_components(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        frames: &[Frame<'_>],
        with: &[String],
        bundle: Operand,
        who: Local,
    ) -> Result<Local, String> {
        let ok = b.set(ValTy::I32, Expr::Op(i32c(1)));
        for name in with {
            let Some(c) = frames.iter().position(|f| f.component.name == *name) else {
                continue;
            };
            let reads = self.read_parts(b, m, frames, &[c], bundle.clone(), who)?;
            let has = b.load(MemTy::U8, l(reads[0][0]), 0);
            b.assign(ok, Expr::Bin(BinOp::And, ValTy::I32, l(ok), l(has)));
        }
        Ok(ok)
    }

    /// `patina.dispatch.<Component>.<event>(bundle, target, target_id, other,
    /// other_id)`: one event of one component. The handler that fits runs (a
    /// player's goes to the handler for players when there is one, and a handler
    /// whose parameter says `with` runs only for an entity that has those
    /// components), in its own nested run, over the frames of every component the run
    /// reaches on the entity; the vars it changed are written back.
    pub fn dispatch(
        &self,
        m: &mut Module,
        d: &UseDispatch<'_>,
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;

        let mut b = FnBuilder::new(
            dispatch_name(&frames[d.component], &d.event),
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
            vec![],
        );
        let (handle, target, target_id, user, user_id) =
            (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
        let reads = self.read_parts(&mut b, m, frames, &d.reach, l(handle), target)?;
        // Not ours, or something it needs is missing: nothing runs.
        for rs in &reads {
            let present = b.load(MemTy::U8, l(rs[0]), 0);
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| b.ret(vec![]));
        }

        let mut failure: Result<(), String> = Ok(());
        let mut run =
            |b: &mut FnBuilder, m: &mut Module, h: &HandlerSig, label: u32, args: Vec<Operand>| {
                let with = h.params.first().map(|p| p.with.clone()).unwrap_or_default();
                let fits = match self.has_components(b, m, frames, &with, l(handle), user) {
                    Ok(x) => x,
                    Err(e) => {
                        failure = Err(e);
                        return;
                    }
                };
                let mut inner = Ok(());
                b.if_(l(fits), |b| {
                    b.call(begin.clone(), vec![], &[ValTy::I32]);
                    b.emit(Inst::Call {
                        callee: enter.clone(),
                        args: vec![i32c(label as i32), i64c(0)],
                        results: vec![],
                    });
                    let (ctx, olds) = match self.load_frames(b, m, frames, &d.reach, &reads) {
                        Ok(x) => x,
                        Err(e) => {
                            inner = Err(e);
                            return;
                        }
                    };
                    let mut call_args = vec![l(ctx), l(target), l(target_id)];
                    call_args.extend(args);
                    b.call_fn(&h.qualified, call_args, &[]);
                    if let Err(e) = self.write_back(b, m, &olds, l(handle), target) {
                        inner = Err(e);
                    }
                    b.emit(Inst::Call {
                        callee: leave.clone(),
                        args: vec![i64c(0)],
                        results: vec![],
                    });
                    b.call(commit.clone(), vec![], &[ValTy::I32]);
                    b.ret(vec![]);
                });
                if let Err(e) = inner {
                    failure = Err(e);
                }
            };

        // A player's event goes to the handler for players; anything else's, or a
        // player's when there is none (or it doesn't fit), to the handler for
        // anything [D21].
        if let Some((h, label)) = d.player {
            let r = b.call_fn(
                FIND_PLAYER,
                vec![l(user)],
                &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
            );
            b.if_(l(r[0]), |b| {
                run(
                    b,
                    m,
                    h,
                    label,
                    vec![l(r[1]), l(r[2]), l(r[3]), l(user), l(user_id)],
                );
            });
        }
        if let Some((h, label)) = d.other {
            let args = if matches!(d.event, DispatchEvent::Script(_)) {
                vec![]
            } else {
                vec![l(user), l(user_id)]
            };
            run(&mut b, m, h, label, args);
        }
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.remote.<Component>.<fn>(target, target_id, params…)`: a function of a
    /// component on another entity (`player.CoinPurse.earn(1)`), called inside the
    /// caller's run: the components it reaches are loaded from that entity, and
    /// written back when it succeeds. An entity without the component fails the run.
    pub fn remote_entry(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
        component: usize,
        f: &patina_sema::items::FnSig,
        reach: &[usize],
        params: &[ValTy],
        results: &[ValTy],
    ) -> Result<Function, String> {
        let name = patina_ir::remote_entry(&f.qualified);
        let mut ps = vec![ValTy::I64, ValTy::I64];
        ps.extend_from_slice(params);
        let mut b = FnBuilder::new(name, ps, results.to_vec());
        let (target, target_id) = (b.param(0), b.param(1));
        let bundle = l(b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global))));
        let reads = self.read_parts(&mut b, m, frames, reach, bundle.clone(), target)?;
        let why = format!("the entity has no {}", frames[component].component.name);
        let (wp, wl) = (m.data(why.as_bytes().to_vec()), why.len() as i32);
        for rs in &reads {
            let present = b.load(MemTy::U8, l(rs[0]), 0);
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| {
                b.call_fn(
                    crate::glue_ext::FAIL_HERE,
                    vec![Operand::Data(wp), i32c(wl)],
                    &[],
                );
            });
        }
        let (ctx, olds) = self.load_frames(&mut b, m, frames, reach, &reads)?;
        let mut args = vec![l(ctx), l(target), l(target_id)];
        args.extend((0..params.len()).map(|i| l(b.param(2 + i))));
        let r = b.call_fn(&f.qualified, args, results);
        let ok = match f.fails {
            Some(_) => b.bin32(BinOp::Eq, l(r[0]), i32c(-1)),
            None => b.set(ValTy::I32, Expr::Op(i32c(1))),
        };
        let mut failure = Ok(());
        b.if_(l(ok), |b| {
            if let Err(e) = self.write_back(b, m, &olds, bundle.clone(), target) {
                failure = Err(e);
            }
        });
        failure?;
        b.ret(r.into_iter().map(l).collect());
        Ok(b.finish())
    }

    // ---- exports -------------------------------------------------------------------------

    /// The engine's entry points: `declarations`, `start`, `run-system`, and a
    /// post-return for each that drops the call's heap.
    pub fn exports(
        &self,
        m: &mut Module,
        declarations: Vec<u8>,
        systems: &[&str],
    ) -> Result<(), String> {
        let v = &self.resolved.version;
        let lifecycle = format!("manifold:core/plugin-lifecycle@{v}");
        let systems_if = format!("manifold:ecs/plugin-systems@{v}");
        let decl_len = declarations.len() as i32;
        let decl = m.data(declarations);

        let sig = abi::export_sig(self.types.resolve, &lifecycle, "declarations")?;
        let mut b = FnBuilder::new(
            "patina.export.declarations",
            sig.params.clone(),
            sig.results.clone(),
        );
        let rp = Self::alloc(&mut b, 8, 4);
        b.store(MemTy::I32, l(rp), 0, Operand::Data(decl));
        b.store(MemTy::I32, l(rp), 4, i32c(decl_len));
        b.ret(vec![l(rp)]);
        let mut fns = vec![(sig.module.clone(), b.finish())];

        let sig = abi::export_sig(self.types.resolve, &lifecycle, "start")?;
        let ret = self.types.result_of(&lifecycle, "start")?;
        let mut b = FnBuilder::new(
            "patina.export.start",
            sig.params.clone(),
            sig.results.clone(),
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        b.store(MemTy::U8, l(rp), 0, i32c(0));
        b.ret(vec![l(rp)]);
        fns.push((sig.module.clone(), b.finish()));

        let sig = abi::export_sig(self.types.resolve, &systems_if, "run-system")?;
        let ret = self.types.result_of(&systems_if, "run-system")?;
        let mut b = FnBuilder::new(
            "patina.export.run_system",
            sig.params.clone(),
            sig.results.clone(),
        );
        let (id, handle) = (b.param(0), b.param(1));
        for (k, name) in systems.iter().enumerate() {
            let is = b.bin32(BinOp::Eq, l(id), i32c(k as i32));
            b.if_(l(is), |b| {
                b.call_fn(name, vec![l(handle)], &[]);
            });
        }
        // The bundle is lent for the call: the guest gives the borrow back before it
        // returns, as the canonical ABI requires.
        let bundle_if = format!("manifold:ecs/resource-bundle@{v}");
        let drop = patina_ir::Import {
            module: bundle_if.clone(),
            name: "[resource-drop]resource-bundle-handle".into(),
            params: vec![ValTy::I32],
            results: vec![],
        };
        m.import(drop.clone());
        b.emit(Inst::Call {
            callee: Callee::Import {
                module: drop.module,
                name: drop.name,
            },
            args: vec![l(handle)],
            results: vec![],
        });
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        b.store(MemTy::U8, l(rp), 0, i32c(0));
        b.ret(vec![l(rp)]);
        fns.push((sig.module.clone(), b.finish()));

        let mut post = FnBuilder::new(POST, vec![ValTy::I32], vec![]);
        post.call_fn(runtime::RESET, vec![], &[]);
        post.ret(vec![]);
        m.functions.push(post.finish());

        for (name, f) in fns {
            m.exports.push(Export {
                name: name.clone(),
                func: f.name.clone(),
            });
            m.exports.push(Export {
                name: format!("cabi_post_{name}"),
                func: POST.into(),
            });
            m.functions.push(f);
        }
        m.exports.push(Export {
            name: runtime::REALLOC.into(),
            func: runtime::REALLOC.into(),
        });
        Ok(())
    }

    pub fn find_player_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.find_player(m)
    }
}

pub fn dispatch_name(frame: &Frame<'_>, event: &DispatchEvent) -> String {
    match event {
        DispatchEvent::Use => format!("patina.dispatch.{}.use", frame.component.name),
        DispatchEvent::Touch => format!("patina.dispatch.{}.touch", frame.component.name),
        DispatchEvent::Script(k) => format!("patina.dispatch.{}.on.{k}", frame.component.name),
    }
}

pub fn decode_name(mod_id: &str, part: &Part) -> String {
    format!("patina.part.decode.{}", part.key(mod_id))
}

pub fn encode_name(mod_id: &str, part: &Part) -> String {
    format!("patina.part.encode.{}", part.key(mod_id))
}
