//! Paused calls that wait for an event (lang-core-3 I4c, on the engine's E1,
//! `tasks.pause-on`, host feature `task_event_waits`): `wait mover.arrived`,
//! `wait foe.Health.died`, and an event arm of `wait first`.
//!
//! In a mod whose code waits for an event ([`Glue::events`]) the task state of
//! [`crate::tasks`] has more after its 56 bytes:
//!
//! | Offset | Value |
//! |---|---|
//! | 320 | the key of the event this resume came of, 0 for none (taken by the site it is for) |
//! | 328 | the lasting id its record names (a raise's; 0 for an entity event) |
//! | 336, 340 | where the record's values are and how many bytes: a raise's `args`, an entity event's bytes |
//! | 344 | how many events the pause waits for |
//! | 348 | how many entities whose going ends it |
//! | 352 | the events: 16 bytes each (lasting id, key), at most [`MAX_LIST`] |
//! | 608 | the entities: 8 bytes each (lasting id), at most [`MAX_LIST`] |
//!
//! The lists start empty at each task's resume and are dropped when a race
//! resolves ([`task_rt::EVENTS_CLEAR`]); a wake set leaves them, so a racing
//! call's events stay in the race's pause. A mod with no event wait has none of
//! this, and builds byte for byte as before.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::task_rt;
use patina_ir::{
    BinOp, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
};
use patina_sema::UnitSig;

use crate::glue::Glue;
use patina_link::codec::{Skips, read_varint, read_varint32};

/// Where the woken event's key is.
pub(crate) const WOKE_KEY: u32 = 320;
const WOKE_ID: u32 = 328;
const WOKE_PTR: u32 = 336;
const WOKE_LEN: u32 = 340;
/// How many events, and how many entities, the pause waits on.
pub(crate) const EVENTS: u32 = 344;
pub(crate) const GONES: u32 = 348;
/// The lists.
pub(crate) const EVENTS_AT: i32 = 352;
pub(crate) const GONES_AT: i32 = 608;
/// The most of each list: as many as the engine's (`TASK_WAKE_MAX`).
pub(crate) const MAX_LIST: i32 = 16;
/// The state's size with all of it.
pub(crate) const STATE_WITH_EVENTS: u32 = 736;
/// In a mod that calls a dependency's function that waits [crossmod-1 W], after
/// all that: the signal key the pause waits on (0 for none), the one this resume
/// came of (0 for none; taken by its site), and where its payload is.
pub(crate) const SIGNAL_KEY: u32 = 736;
const WOKE_SIGNAL: u32 = 744;
const WOKE_SIGNAL_PTR: u32 = 752;
const WOKE_SIGNAL_LEN: u32 = 756;
/// In a mod that answers another mod's call of a function that waits [crossmod-1
/// W]: the task being resumed, and whether its code ended it (`finish-waiting`),
/// so the task system does not `finish` it too.
pub(crate) const CURRENT_TASK: u32 = 760;
pub(crate) const ENDED: u32 = 768;
/// The state's size with the signals and the waiting calls.
pub(crate) const STATE_WITH_SIGNALS: u32 = 776;

fn st(b: &mut FnBuilder, g: GlobalId) -> Local {
    b.set(ValTy::I32, Expr::Op(Operand::Global(g)))
}

impl Glue<'_> {
    /// The runtime of a call to a dependency's function that waits: `on_signal`
    /// and `take_signal` ([`task_rt`]) [crossmod-1 W].
    pub fn signal_runtime(&self, state: GlobalId) -> Vec<Function> {
        let mut b = FnBuilder::new(task_rt::ON_SIGNAL, vec![ValTy::I64], vec![]);
        let s = st(&mut b, state);
        b.store(MemTy::I64, l(s), SIGNAL_KEY, l(b.param(0)));
        b.ret(vec![]);
        let on = b.finish();
        let mut b = FnBuilder::new(
            task_rt::TAKE_SIGNAL,
            vec![ValTy::I64],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let s = st(&mut b, state);
        let woke = b.load(MemTy::I64, l(s), WOKE_SIGNAL);
        let same = b.bin64(BinOp::Eq, l(woke), l(b.param(0)));
        let some = b.bin64(BinOp::Ne, l(woke), i64c(0));
        let taken = b.bin32(BinOp::And, l(same), l(some));
        b.if_(l(taken), |b| {
            b.store(MemTy::I64, l(s), WOKE_SIGNAL, i64c(0));
            let p = b.load(MemTy::I32, l(s), WOKE_SIGNAL_PTR);
            let n = b.load(MemTy::I32, l(s), WOKE_SIGNAL_LEN);
            b.ret(vec![i32c(1), l(p), l(n)]);
        });
        b.ret(vec![i32c(0), i32c(0), i32c(0)]);
        vec![on, b.finish()]
    }

    /// A due task's wake, in a mod that calls a dependency's function that waits:
    /// the signal it came of, and its payload, kept for the site that waits on it;
    /// no signal waited on yet [crossmod-1 W]. `p` is not moved.
    pub(crate) fn read_woke_signal(&self, b: &mut FnBuilder, p: Local, s: Local) {
        b.store(MemTy::I64, l(s), SIGNAL_KEY, i64c(0));
        b.store(MemTy::I64, l(s), WOKE_SIGNAL, i64c(0));
        let q = b.set(ValTy::I32, Expr::Op(l(p)));
        let tag = read_varint32(b, q);
        let is_signal = b.bin32(BinOp::Eq, l(tag), i32c(2));
        b.if_(l(is_signal), |b| {
            let key = read_varint(b, q);
            let n = read_varint32(b, q);
            b.store(MemTy::I64, l(s), WOKE_SIGNAL, l(key));
            b.store(MemTy::I32, l(s), WOKE_SIGNAL_PTR, l(q));
            b.store(MemTy::I32, l(s), WOKE_SIGNAL_LEN, l(n));
        });
    }

    /// The runtime of event waits: `on_event`, `gone_on`, `take_event` and
    /// `events_clear` ([`task_rt`]).
    pub fn event_runtime(&self, m: &mut Module, state: GlobalId) -> Vec<Function> {
        let mut out = Vec::new();
        let (full, flen) = (
            m.data(b"a paused call waits for more than 16 events".to_vec()),
            43,
        );
        // on_event(entity, key) and gone_on(entity): one more, or the run fails.
        for (name, count, at, wide) in [
            (task_rt::ON_EVENT, EVENTS, EVENTS_AT, true),
            (task_rt::GONE_ON, GONES, GONES_AT, false),
        ] {
            let params = if wide {
                vec![ValTy::I64, ValTy::I64]
            } else {
                vec![ValTy::I64]
            };
            let mut b = FnBuilder::new(name, params, vec![]);
            let s = st(&mut b, state);
            let n = b.load(MemTy::I32, l(s), count);
            let over = b.bin32(BinOp::GeS, l(n), i32c(MAX_LIST));
            b.if_(l(over), |b| {
                b.call_fn(
                    crate::glue_ext::FAIL_HERE,
                    vec![Operand::Data(full), i32c(flen)],
                    &[],
                );
            });
            let size = if wide { 16 } else { 8 };
            let off = b.bin32(BinOp::Mul, l(n), i32c(size));
            let off = b.bin32(BinOp::Add, l(off), i32c(at));
            let e = b.bin32(BinOp::Add, l(s), l(off));
            b.store(MemTy::I64, l(e), 0, l(b.param(0)));
            if wide {
                b.store(MemTy::I64, l(e), 8, l(b.param(1)));
            }
            let n1 = b.bin32(BinOp::Add, l(n), i32c(1));
            b.store(MemTy::I32, l(s), count, l(n1));
            b.ret(vec![]);
            out.push(b.finish());
        }
        // take_event(key, id) -> (taken, ptr, len)
        let mut b = FnBuilder::new(
            task_rt::TAKE_EVENT,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let s = st(&mut b, state);
        let key = b.load(MemTy::I64, l(s), WOKE_KEY);
        let same = b.bin64(BinOp::Eq, l(key), l(b.param(0)));
        let id = b.load(MemTy::I64, l(s), WOKE_ID);
        let any = b.bin64(BinOp::Eq, l(b.param(1)), i64c(0));
        let its = b.bin64(BinOp::Eq, l(id), l(b.param(1)));
        let whose = b.bin32(BinOp::Or, l(any), l(its));
        let taken = b.bin32(BinOp::And, l(same), l(whose));
        let unset = b.bin64(BinOp::Ne, l(key), i64c(0));
        let taken = b.bin32(BinOp::And, l(taken), l(unset));
        b.if_(l(taken), |b| {
            b.store(MemTy::I64, l(s), WOKE_KEY, i64c(0));
            let p = b.load(MemTy::I32, l(s), WOKE_PTR);
            let n = b.load(MemTy::I32, l(s), WOKE_LEN);
            b.ret(vec![i32c(1), l(p), l(n)]);
        });
        b.ret(vec![i32c(0), i32c(0), i32c(0)]);
        out.push(b.finish());
        // events_clear()
        let mut b = FnBuilder::new(task_rt::EVENTS_CLEAR, vec![], vec![]);
        let s = st(&mut b, state);
        b.store(MemTy::I32, l(s), EVENTS, i32c(0));
        b.store(MemTy::I32, l(s), GONES, i32c(0));
        b.ret(vec![]);
        out.push(b.finish());
        out
    }

    /// A due task's `WokeBy` at `p` (advancing it), in a mod that waits for
    /// events: whether it was cancelled. The event a resume came of (tag 7, `Event
    /// { key, payload }`) is kept in the state for the site it is for, its record
    /// read: a raise's lasting id and values, an entity event's bytes. The pause's
    /// lists start empty.
    pub(crate) fn read_woke_events(&self, b: &mut FnBuilder, p: Local, s: Local) -> Local {
        b.store(MemTy::I64, l(s), WOKE_KEY, i64c(0));
        b.store(MemTy::I32, l(s), EVENTS, i32c(0));
        b.store(MemTy::I32, l(s), GONES, i32c(0));
        let tag = read_varint32(b, p);
        for t in [1, 3, 6] {
            let is = b.bin32(BinOp::Eq, l(tag), i32c(t));
            b.if_(l(is), |b| {
                read_varint(b, p);
            });
        }
        let is_signal = b.bin32(BinOp::Eq, l(tag), i32c(2));
        b.if_(l(is_signal), |b| {
            read_varint(b, p);
            let n = read_varint32(b, p);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
        });
        let is_event = b.bin32(BinOp::Eq, l(tag), i32c(7));
        let script = self.resolved.script_event;
        let summed = self.resolved.script_event_summed;
        let entity = self.resolved.entity_record_variant;
        b.if_(l(is_event), |b| {
            let key = read_varint(b, p);
            let n = read_varint32(b, p);
            let end = b.bin32(BinOp::Add, l(p), l(n));
            // A fill's end is no host event: its payload is a `FillDone`, whose job
            // is the lasting id its pause named [world-fill].
            let record = if self.fills {
                let fill_key = patina_host::fnv1a(
                    patina_ir::lower::FILL_EVENT.as_bytes(),
                    patina_host::FNV_OFFSET,
                ) as i64;
                let is_fill = b.bin64(BinOp::Eq, l(key), i64c(fill_key));
                b.if_(l(is_fill), |b| {
                    let q = b.set(ValTy::I32, Expr::Op(l(p)));
                    let job = read_varint(b, q);
                    b.store(MemTy::I64, l(s), WOKE_ID, l(job));
                    b.store(MemTy::I32, l(s), WOKE_PTR, l(p));
                    b.store(MemTy::I32, l(s), WOKE_LEN, l(n));
                });
                Some(b.un(UnOp::Eqz, ValTy::I32, l(is_fill)))
            } else {
                None
            };
            let parse = |b: &mut FnBuilder| {
                // The record: `HostEventRecord { tick, event }`.
                let q = b.set(ValTy::I32, Expr::Op(l(p)));
                read_varint(b, q);
                let variant = read_varint32(b, q);
                b.store(MemTy::I64, l(s), WOKE_ID, i64c(0));
                b.store(MemTy::I32, l(s), WOKE_PTR, i32c(0));
                b.store(MemTy::I32, l(s), WOKE_LEN, i32c(0));
                // A raise: `{ entity, id, key, args, … }`, summed or not.
                for v in [script, summed].into_iter().flatten() {
                    let is = b.bin32(BinOp::Eq, l(variant), i32c(v as i32));
                    b.if_(l(is), |b| {
                        read_varint(b, q);
                        let id = read_varint(b, q);
                        b.store(MemTy::I64, l(s), WOKE_ID, l(id));
                        let kn = read_varint32(b, q);
                        b.assign(q, Expr::Bin(BinOp::Add, ValTy::I32, l(q), l(kn)));
                        let an = read_varint32(b, q);
                        b.store(MemTy::I32, l(s), WOKE_PTR, l(q));
                        b.store(MemTy::I32, l(s), WOKE_LEN, l(an));
                    });
                }
                // An entity event: its bytes.
                let is = b.bin32(BinOp::Eq, l(variant), i32c(entity as i32));
                b.if_(l(is), |b| {
                    let en = read_varint32(b, q);
                    b.store(MemTy::I32, l(s), WOKE_PTR, l(q));
                    b.store(MemTy::I32, l(s), WOKE_LEN, l(en));
                });
            };
            match record {
                Some(not_fill) => b.if_(l(not_fill), |b| parse(b)),
                None => parse(b),
            }
            b.store(MemTy::I64, l(s), WOKE_KEY, l(key));
            b.assign(p, Expr::Op(l(end)));
        });
        b.bin32(BinOp::Eq, l(tag), i32c(6))
    }

    /// The decoders of the events the mod's code waits for
    /// ([`task_rt::EVENT_TAKE`], each by the name after it): a raise's values read
    /// as its handlers read them ([`patina_link::wire::decode`]); `PathFollower.arrived`,
    /// whether the entity event is a `PathDone` that arrived.
    pub fn event_decoders(
        &self,
        m: &Module,
        components: &[UnitSig],
    ) -> Result<Vec<Function>, String> {
        let mut names = std::collections::BTreeSet::new();
        for f in &m.functions {
            patina_link::scan::calls_with_prefix(&f.body, task_rt::EVENT_TAKE, &mut names);
        }
        let mut out = Vec::new();
        let mut skips = Skips::new(&self.bundle.schemas);
        for name in names {
            let decoder = &name[task_rt::EVENT_TAKE.len()..];
            if decoder == "PathFollower.arrived" {
                out.push(self.arrived_decoder(&name, &mut skips)?);
                continue;
            }
            let values = self.raise_values(decoder, components)?;
            let mut results = vec![ValTy::I32];
            for t in &values {
                results.extend(patina_ir::lower::flat(*t));
            }
            let mut b = FnBuilder::new(name.clone(), vec![ValTy::I32, ValTy::I32], results);
            let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
            let mut rets = vec![i32c(1)];
            for t in values {
                let outs: Vec<Local> = patina_ir::lower::flat(t)
                    .into_iter()
                    .map(|v| b.local(v))
                    .collect();
                patina_link::wire::decode(&mut b, t, &outs, &mut 0, p);
                rets.extend(outs.into_iter().map(l));
            }
            b.ret(rets);
            out.push(b.finish());
        }
        out.extend(skips.finish()?);
        Ok(out)
    }

    /// The values of the mod's event `<namespace>:<component>.<event>` (the namespace
    /// it keys what it declares in [K1]), in order.
    fn raise_values(
        &self,
        decoder: &str,
        components: &[UnitSig],
    ) -> Result<Vec<patina_sema::Ty>, String> {
        let own = format!("{}:", self.key_ns);
        let rest = decoder
            .strip_prefix(&own)
            .ok_or_else(|| format!("an event of another mod is waited for: `{decoder}`"))?;
        let (comp, event) = rest
            .split_once('.')
            .ok_or_else(|| format!("an event's name without its component: `{decoder}`"))?;
        let c = components
            .iter()
            .find(|c| c.foreign.is_none() && crate::decls::snake(&c.name) == comp)
            .ok_or_else(|| format!("no component raises `{decoder}`"))?;
        let e = c
            .events
            .iter()
            .find(|e| e.name == event)
            .ok_or_else(|| format!("no event `{decoder}`"))?;
        Ok(e.params.iter().map(|(_, t)| *t).collect())
    }

    /// `PathFollower.arrived`'s decoder: whether the entity event's bytes are a
    /// `PathDone` whose kind is `Arrived`.
    fn arrived_decoder(&self, name: &str, skips: &mut Skips<'_>) -> Result<Function, String> {
        let Some((_, _, variant, kind)) = self.resolved.arrived else {
            return Err("this engine's entities have no path to arrive at the end of".into());
        };
        let v = self
            .bundle
            .schemas
            .variant("EntityEvent", "PathDone")?
            .clone();
        let patina_host::schema::Payload::Struct(fields) = &v.payload else {
            return Err("`EntityEvent::PathDone` carries no fields".into());
        };
        let mut b = FnBuilder::new(
            name.to_string(),
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
        let tag = read_varint32(&mut b, p);
        let is = b.bin32(BinOp::Eq, l(tag), i32c(variant as i32));
        let not = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(is));
        b.if_(l(not), |b| b.ret(vec![i32c(0)]));
        for f in fields {
            if f.name == "kind" {
                let said = read_varint32(&mut b, p);
                let arrived = b.bin32(BinOp::Eq, l(said), i32c(kind as i32));
                b.ret(vec![l(arrived)]);
                return Ok(b.finish());
            }
            skips.skip(&mut b, &f.ty, p);
        }
        Err("`EntityEvent::PathDone` lacks its kind".into())
    }
}

/// A settle step's pause in a mod that waits for events: the `gone` list, written
/// where `TaskWake` has it, at `q` (advancing it).
/// A pause's `signals` in a mod that calls a dependency's function that waits: the
/// key its site waits on, or none, then none for the next pause [crossmod-1 W].
pub(crate) fn write_signals(b: &mut FnBuilder, s: Local, q: Local) {
    let k = b.load(MemTy::I64, l(s), SIGNAL_KEY);
    let some = b.bin64(BinOp::Ne, l(k), i64c(0));
    b.if_else(
        l(some),
        |b| {
            put(b, q, i64c(1));
            put(b, q, l(k));
        },
        |b| put(b, q, i64c(0)),
    );
    b.store(MemTy::I64, l(s), SIGNAL_KEY, i64c(0));
}

pub(crate) fn write_gones(b: &mut FnBuilder, s: Local, q: Local) {
    let n = b.load(MemTy::I32, l(s), GONES);
    let n64 = b.un(patina_ir::UnOp::ExtendU, ValTy::I32, l(n));
    put(b, q, l(n64));
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(k), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let off = b.bin32(BinOp::Mul, l(k), i32c(8));
        let off = b.bin32(BinOp::Add, l(off), i32c(GONES_AT));
        let e = b.bin32(BinOp::Add, l(s), l(off));
        let id = b.load(MemTy::I64, l(e), 0);
        put(b, q, l(id));
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
}

/// The events a pause waits for, as `pause-on` takes them (`Vec<(u64, u64)>`): a
/// buffer and its length.
pub(crate) fn events_bytes(b: &mut FnBuilder, s: Local) -> (Local, Local) {
    let n = b.load(MemTy::I32, l(s), EVENTS);
    let room = b.bin32(BinOp::Mul, l(n), i32c(20));
    let room = b.bin32(BinOp::Add, l(room), i32c(8));
    let buf = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(room), i32c(1)],
        &[ValTy::I32],
    )[0];
    let q = b.set(ValTy::I32, Expr::Op(l(buf)));
    let n64 = b.un(patina_ir::UnOp::ExtendU, ValTy::I32, l(n));
    put(b, q, l(n64));
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(k), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let off = b.bin32(BinOp::Mul, l(k), i32c(16));
        let off = b.bin32(BinOp::Add, l(off), i32c(EVENTS_AT));
        let e = b.bin32(BinOp::Add, l(s), l(off));
        let id = b.load(MemTy::I64, l(e), 0);
        put(b, q, l(id));
        let key = b.load(MemTy::I64, l(e), 8);
        put(b, q, l(key));
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let len = b.bin32(BinOp::Sub, l(q), l(buf));
    (buf, len)
}

fn put(b: &mut FnBuilder, q: Local, v: Operand) {
    let next = b.call_fn(
        patina_link::codec::VARINT_WRITE,
        vec![l(q), v],
        &[ValTy::I32],
    )[0];
    b.assign(q, Expr::Op(l(next)));
}
