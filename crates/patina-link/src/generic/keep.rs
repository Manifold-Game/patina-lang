//! Where a generic host's units keep their state between runs, and how a run starts
//! from it and ends by keeping it.
//!
//! Every run makes its frames fresh, at their starting values, and resets the heap
//! when it ends, so the module's memory doesn't grow with the runs. Between runs a
//! unit's state is its vars as bytes ([`crate::state`]), kept in one of two places:
//!
//! - **In the module** ([`Keeping::InModule`]), for a host whose units are
//!   singletons (the toy): every unit's bytes in one blob, in a region of memory the
//!   heap goes around ([`patina_ir::runtime::Kept`]). The first run loads persisted
//!   vars instead; every run after decodes the blob.
//! - **In the host** ([`Keeping::ByHost`]), for a host that runs a copy of each unit
//!   for each handle it is attached to (`guest.instances`): a run for a handle asks
//!   the host for each attached unit's bytes for that handle, and gives back those
//!   that changed. A unit the handle doesn't carry runs on a fresh frame, isn't
//!   saved, and hears no events.

use std::collections::BTreeMap;

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::runtime::{self, Kept};
use patina_ir::{BinOp, Callee, Function, Inst, Local, MemTy, Module, Operand, ValTy};
use patina_sema::UnitSig;
use patina_wasm::abi::CoreSig;

use super::paused::{self, Paused};
use super::{GenericBackend, guest};
use crate::state;

/// `patina.generic.state_load(unit, unit_len, handle) -> (some, bytes, len)`.
const LOAD: &str = "patina.generic.state_load";
/// `patina.generic.state_save(unit, unit_len, handle, bytes, len)`.
const SAVE: &str = "patina.generic.state_save";

/// Unit `ci`'s state encoder ([`state::encoder`]).
fn encode_name(ci: usize) -> String {
    format!("patina.state.encode.{ci}")
}

/// Unit `ci`'s state decoder ([`state::decoder`]).
fn decode_name(ci: usize) -> String {
    format!("patina.state.decode.{ci}")
}

/// The host's two functions that keep instances' state, as the module imports
/// them (`guest.instances`), checked when the host loads.
#[derive(Clone, Debug)]
pub struct InstanceCalls {
    /// `load: func(unit: string, handle: u64) -> option<list<u8>>`.
    pub load: CoreSig,
    /// `save: func(unit: string, handle: u64, state: list<u8>)`.
    pub save: CoreSig,
    /// Where the list is in the load's `option<list<u8>>`.
    pub payload: u32,
}

/// Where a module keeps its units' state between runs.
pub(super) enum Keeping<'a> {
    /// In a kept region of its own memory; the persisted vars, the first run's,
    /// from the host's `guest.persist`.
    InModule(Kept, Option<&'a guest::Persist>),
    /// In the host, by unit and handle.
    ByHost(&'a InstanceCalls),
}

/// What a run's start left for its end: for an instance host, each attached unit's
/// local that says whether the handle carries it, and the bytes it started from.
#[derive(Default)]
pub(super) struct Started {
    carried: BTreeMap<usize, (Local, Local, Local)>,
}

impl Started {
    /// Whether the handle carries unit `ci`: `None` when every unit is a singleton,
    /// which is always there.
    pub(super) fn carried(&self) -> Option<BTreeMap<usize, Local>> {
        match self.carried.is_empty() {
            true => None,
            false => Some(self.carried.iter().map(|(c, (k, _, _))| (*c, *k)).collect()),
        }
    }
}

impl<'a> Keeping<'a> {
    /// How `be` keeps state: in the host when it keeps instances, else in a kept
    /// region of `m`'s memory (whose globals this makes).
    pub(super) fn of(be: &'a GenericBackend, m: &mut Module) -> Keeping<'a> {
        match &be.instances {
            Some(calls) => Keeping::ByHost(calls),
            None => Keeping::InModule(
                Kept {
                    limit: m.global(0),
                    lo: m.global(0),
                    hi: m.global(0),
                },
                be.guest.persist.as_ref(),
            ),
        }
    }

    /// The kept region, for a module of singletons.
    pub(super) fn kept(&self) -> Option<Kept> {
        match self {
            Keeping::InModule(k, _) => Some(*k),
            Keeping::ByHost(_) => None,
        }
    }

    /// Whether the entry is given the handle it runs for.
    pub(super) fn by_handle(&self) -> bool {
        matches!(self, Keeping::ByHost(_))
    }

    /// The runtime's allocator and reset for this keeping, and the functions that
    /// encode and decode each unit's state, the codecs' own, and the host's glue.
    pub(super) fn functions(&self, units: &[UnitSig], layouts: &[FrameLayout]) -> Vec<Function> {
        let mut out = match self {
            Keeping::InModule(k, _) => {
                let mut fs: Vec<Function> = runtime::functions()
                    .into_iter()
                    .filter(|f| {
                        ![runtime::ALLOC, runtime::ALLOC_BARE, runtime::RESET]
                            .contains(&f.name.as_str())
                    })
                    .collect();
                fs.extend(runtime::kept_functions(*k));
                fs
            }
            Keeping::ByHost(calls) => {
                let mut fs = runtime::functions();
                fs.extend(host_glue(calls));
                fs
            }
        };
        for (ci, (c, layout)) in units.iter().zip(layouts).enumerate() {
            out.push(state::encoder(&encode_name(ci), c, layout));
            out.push(state::decoder(&decode_name(ci), c, layout));
        }
        out.extend(state::runtime_fns());
        out
    }

    /// The host's imports this keeping calls.
    pub(super) fn imports(&self) -> Vec<patina_ir::Import> {
        match self {
            Keeping::InModule(..) => Vec::new(),
            Keeping::ByHost(calls) => vec![calls.load.import(), calls.save.import()],
        }
    }

    /// At a run's start, after its frames are made (`ctx`): each unit's state put
    /// into its frame.
    pub(super) fn begin(&self, b: &mut FnBuilder, m: &mut Module, s: &Scope<'_>) -> Started {
        let Scope {
            ctx,
            handle,
            units,
            layouts,
            paused,
        } = *s;
        let frame = |b: &mut FnBuilder, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);
        match self {
            Keeping::InModule(k, persist) => {
                let kept = b.bin32(BinOp::Ne, Operand::Global(k.lo), i32c(0));
                b.if_else(
                    l(kept),
                    |b| {
                        let q = b.set(ValTy::I32, patina_ir::Expr::Op(Operand::Global(k.lo)));
                        for ci in kept_units(units, paused) {
                            let n = b.load(MemTy::I32, l(q), 0);
                            let at = b.bin32(BinOp::Add, l(q), i32c(4));
                            let f = frame(b, ci);
                            decode_unit(b, ci, &units[ci], at, n, f, paused);
                            let next = b.bin32(BinOp::Add, l(at), l(n));
                            b.assign(q, patina_ir::Expr::Op(l(next)));
                        }
                    },
                    // The first run: the persisted vars, from the host.
                    |b| {
                        for (ci, (c, layout)) in units.iter().zip(layouts).enumerate() {
                            let f = frame(b, ci);
                            guest::load_persisted(b, m, f, c, layout, *persist);
                        }
                    },
                );
                Started::default()
            }
            Keeping::ByHost(_) => {
                let mut started = Started::default();
                for (ci, c) in units.iter().enumerate().filter(|(_, c)| c.is_attached()) {
                    let (name, len) = name_of(m, c);
                    let r = b.call_fn(LOAD, vec![name, len, handle.clone()], &[ValTy::I32; 3]);
                    let f = frame(b, ci);
                    let has = b.bin32(BinOp::Ne, l(r[2]), i32c(0));
                    let some_bytes = b.bin32(BinOp::And, l(r[0]), l(has));
                    b.if_(l(some_bytes), |b| {
                        decode_unit(b, ci, c, r[1], r[2], f, paused);
                    });
                    started.carried.insert(ci, (r[0], r[1], r[2]));
                }
                started
            }
        }
    }

    /// At a run's end, before the heap is reset: each unit's state kept, from its
    /// frame.
    pub(super) fn end(&self, b: &mut FnBuilder, m: &mut Module, s: &Scope<'_>, started: &Started) {
        let Scope {
            ctx,
            handle,
            units,
            paused,
            ..
        } = *s;
        let frame = |b: &mut FnBuilder, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);
        match self {
            Keeping::InModule(k, _) => {
                // Every unit's bytes, then one blob of them, each after its length.
                let mut parts = Vec::new();
                let total = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
                for ci in kept_units(units, paused) {
                    let f = frame(b, ci);
                    let r = encode_unit(b, ci, &units[ci], f, paused);
                    let more = b.bin32(BinOp::Add, l(r[1]), i32c(4));
                    b.assign(
                        total,
                        patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(total), l(more)),
                    );
                    parts.push((r[0], r[1]));
                }
                let blob = b.call_fn(runtime::ALLOC, vec![l(total), i32c(8)], &[ValTy::I32])[0];
                let q = b.set(ValTy::I32, patina_ir::Expr::Op(l(blob)));
                for (p, n) in parts {
                    b.store(MemTy::I32, l(q), 0, l(n));
                    let at = b.bin32(BinOp::Add, l(q), i32c(4));
                    b.emit(Inst::Copy {
                        dst: l(at),
                        src: l(p),
                        len: l(n),
                    });
                    let next = b.bin32(BinOp::Add, l(at), l(n));
                    b.assign(q, patina_ir::Expr::Op(l(next)));
                }
                b.emit(Inst::SetGlobal(k.lo, l(blob)));
                b.emit(Inst::SetGlobal(k.hi, l(q)));
            }
            Keeping::ByHost(_) => {
                for (ci, (some, was, was_len)) in &started.carried {
                    let c = &units[*ci];
                    if c.vars.is_empty() && paused.is_none() {
                        continue;
                    }
                    let (name, len) = name_of(m, c);
                    b.if_(l(*some), |b| {
                        let f = frame(b, *ci);
                        let r = encode_unit(b, *ci, c, f, paused);
                        let same = b.call_fn(
                            runtime::STR_EQ,
                            vec![l(r[0]), l(r[1]), l(*was), l(*was_len)],
                            &[ValTy::I32],
                        )[0];
                        let changed = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(same));
                        b.if_(l(changed), |b| {
                            b.call_fn(SAVE, vec![name, len, handle.clone(), l(r[0]), l(r[1])], &[]);
                        });
                    });
                }
            }
        }
    }
}

/// What a run's start and end work over: its frame table, its handle, the mod's
/// units and their frames' layouts, and the mod's paused calls, if its code waits.
#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    /// The run's frame table.
    pub ctx: Local,
    /// The handle the run is about (0 on a host of singletons).
    pub handle: &'a Operand,
    /// The mod's units.
    pub units: &'a [UnitSig],
    /// Each unit's frame layout.
    pub layouts: &'a [FrameLayout],
    /// The mod's paused calls.
    pub paused: Option<&'a Paused<'a>>,
}

/// `patina.generic.state.save() -> area`: the kept state as a `list<u8>` export
/// gives it, through a return area (its bytes, their length).
pub(super) const SAVE_STATE: &str = "patina.generic.state.save";
/// `patina.generic.state.load(bytes, len)`: the kept state replaced.
pub(super) const LOAD_STATE: &str = "patina.generic.state.load";

/// A module of singletons' two snapshot exports (`guest.snapshot`): its kept state
/// (every unit's vars and paused calls, one blob) given out, and put back in a fresh
/// instance. Loaded bytes are the kept region from then on, and the heap goes around
/// them; an empty list starts the module fresh, its persisted vars read again.
pub(super) fn snapshot_fns(k: Kept) -> [Function; 2] {
    let mut b = FnBuilder::new(SAVE_STATE, vec![], vec![ValTy::I32]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(area), 0, Operand::Global(k.lo));
    let len = b.bin32(BinOp::Sub, Operand::Global(k.hi), Operand::Global(k.lo));
    b.store(MemTy::I32, l(area), 4, l(len));
    b.ret(vec![l(area)]);
    let save = b.finish();

    let mut b = FnBuilder::new(LOAD_STATE, vec![ValTy::I32, ValTy::I32], vec![]);
    let (bytes, len) = (b.param(0), b.param(1));
    let none = b.bin32(BinOp::Eq, l(len), i32c(0));
    b.if_else(
        l(none),
        |b| {
            b.emit(Inst::SetGlobal(k.lo, i32c(0)));
            b.emit(Inst::SetGlobal(k.hi, i32c(0)));
        },
        |b| {
            let end = b.bin32(BinOp::Add, l(bytes), l(len));
            b.emit(Inst::SetGlobal(k.lo, l(bytes)));
            b.emit(Inst::SetGlobal(k.hi, l(end)));
        },
    );
    b.call_fn(runtime::RESET, vec![], &[]);
    b.ret(vec![]);
    [save, b.finish()]
}

/// The units whose state a module of singletons keeps, in the blob's order: those
/// with vars, and every unit when the mod's code waits (a unit with no vars may
/// still start tasks).
fn kept_units(units: &[UnitSig], paused: Option<&Paused<'_>>) -> Vec<usize> {
    (0..units.len())
        .filter(|ci| paused.is_some() || !units[*ci].vars.is_empty())
        .collect()
}

/// Unit `ci`'s state, `n` bytes at `at`, put into its frame `f`: its vars; and, in
/// a mod whose code waits, its paused calls after them (the vars' length first, so
/// a unit whose vars changed shape keeps its paused calls) ([`paused`]).
fn decode_unit(
    b: &mut FnBuilder,
    ci: usize,
    c: &UnitSig,
    at: Local,
    n: Local,
    f: Local,
    paused: Option<&Paused<'_>>,
) {
    if paused.is_none() {
        b.call_fn(&decode_name(ci), vec![l(at), l(n), l(f)], &[ValTy::I32]);
        return;
    }
    let room = b.bin32(BinOp::GeS, l(n), i32c(4));
    b.if_(l(room), |b| {
        let vn = b.load(MemTy::I32, l(at), 0);
        let rest = b.bin32(BinOp::Sub, l(n), i32c(4));
        let neg = b.bin32(BinOp::LtS, l(vn), i32c(0));
        let over = b.bin32(BinOp::GtS, l(vn), l(rest));
        let wrong = b.bin32(BinOp::Or, l(neg), l(over));
        let fits = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(wrong));
        // Bytes that say more than they hold are no state: the unit starts fresh.
        b.if_(l(fits), |b| {
            let vars = b.bin32(BinOp::Add, l(at), i32c(4));
            if !c.vars.is_empty() {
                let some = b.bin32(BinOp::Ne, l(vn), i32c(0));
                b.if_(l(some), |b| {
                    b.call_fn(&decode_name(ci), vec![l(vars), l(vn), l(f)], &[ValTy::I32]);
                });
            }
            let tasks = b.bin32(BinOp::Add, l(vars), l(vn));
            let end = b.bin32(BinOp::Add, l(at), l(n));
            b.call_fn(paused::DECODE, vec![i32c(ci as i32), l(tasks), l(end)], &[]);
        });
    });
}

/// Unit `ci`'s state from its frame `f`, as [`decode_unit`] reads it: its bytes and
/// their length.
fn encode_unit(
    b: &mut FnBuilder,
    ci: usize,
    c: &UnitSig,
    f: Local,
    paused: Option<&Paused<'_>>,
) -> Vec<Local> {
    let vars =
        |b: &mut FnBuilder| b.call_fn(&encode_name(ci), vec![l(f)], &[ValTy::I32, ValTy::I32]);
    if paused.is_none() {
        return vars(b);
    }
    let (vp, vn) = match c.vars.is_empty() {
        true => (
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0))),
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0))),
        ),
        false => {
            let r = vars(b);
            (r[0], r[1])
        }
    };
    let t = b.call_fn(
        paused::ENCODE,
        vec![i32c(ci as i32)],
        &[ValTy::I32, ValTy::I32],
    );
    let total = b.bin32(BinOp::Add, l(vn), l(t[1]));
    let total = b.bin32(BinOp::Add, l(total), i32c(4));
    let buf = b.call_fn(runtime::ALLOC, vec![l(total), i32c(8)], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(buf), 0, l(vn));
    let at = b.bin32(BinOp::Add, l(buf), i32c(4));
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(vp),
        len: l(vn),
    });
    let at = b.bin32(BinOp::Add, l(at), l(vn));
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(t[0]),
        len: l(t[1]),
    });
    vec![buf, total]
}

/// A unit's name, as data of the module.
fn name_of(m: &mut Module, c: &UnitSig) -> (Operand, Operand) {
    let d = m.data(c.name.clone().into_bytes());
    (Operand::Data(d), i32c(c.name.len() as i32))
}

/// [`LOAD`] and [`SAVE`]: the host's imports called the canonical ABI's way.
fn host_glue(calls: &InstanceCalls) -> [Function; 2] {
    let mut b = FnBuilder::new(
        LOAD,
        vec![ValTy::I32, ValTy::I32, ValTy::I64],
        vec![ValTy::I32; 3],
    );
    let area = b.call_fn(runtime::ALLOC, vec![i32c(16), i32c(8)], &[ValTy::I32])[0];
    let args = vec![l(b.param(0)), l(b.param(1)), l(b.param(2)), l(area)];
    b.call(
        Callee::Import {
            module: calls.load.module.clone(),
            name: calls.load.name.clone(),
        },
        args,
        &[],
    );
    let some = b.load(MemTy::U8, l(area), 0);
    let bytes = b.load(MemTy::I32, l(area), calls.payload);
    let len = b.load(MemTy::I32, l(area), calls.payload + 4);
    b.ret(vec![l(some), l(bytes), l(len)]);
    let load = b.finish();

    let mut b = FnBuilder::new(
        SAVE,
        vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
        vec![],
    );
    let args = (0..5).map(|i| l(b.param(i))).collect();
    b.call(
        Callee::Import {
            module: calls.save.module.clone(),
            name: calls.save.name.clone(),
        },
        args,
        &[],
    );
    b.ret(vec![]);
    [load, b.finish()]
}
