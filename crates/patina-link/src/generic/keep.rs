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
    pub(super) fn begin(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ctx: Local,
        handle: &Operand,
        units: &[UnitSig],
        layouts: &[FrameLayout],
    ) -> Started {
        let frame = |b: &mut FnBuilder, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);
        match self {
            Keeping::InModule(k, persist) => {
                let kept = b.bin32(BinOp::Ne, Operand::Global(k.lo), i32c(0));
                b.if_else(
                    l(kept),
                    |b| {
                        let q = b.set(ValTy::I32, patina_ir::Expr::Op(Operand::Global(k.lo)));
                        for (ci, _) in units.iter().enumerate().filter(|(_, c)| !c.vars.is_empty())
                        {
                            let n = b.load(MemTy::I32, l(q), 0);
                            let at = b.bin32(BinOp::Add, l(q), i32c(4));
                            let f = frame(b, ci);
                            b.call_fn(&decode_name(ci), vec![l(at), l(n), l(f)], &[ValTy::I32]);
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
                        b.call_fn(
                            &decode_name(ci),
                            vec![l(r[1]), l(r[2]), l(f)],
                            &[ValTy::I32],
                        );
                    });
                    started.carried.insert(ci, (r[0], r[1], r[2]));
                }
                started
            }
        }
    }

    /// At a run's end, before the heap is reset: each unit's state kept, from its
    /// frame.
    pub(super) fn end(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ctx: Local,
        handle: &Operand,
        units: &[UnitSig],
        started: &Started,
    ) {
        let frame = |b: &mut FnBuilder, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);
        match self {
            Keeping::InModule(k, _) => {
                // Every unit's bytes, then one blob of them, each after its length.
                let mut parts = Vec::new();
                let total = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
                for (ci, _) in units.iter().enumerate().filter(|(_, c)| !c.vars.is_empty()) {
                    let f = frame(b, ci);
                    let r = b.call_fn(&encode_name(ci), vec![l(f)], &[ValTy::I32, ValTy::I32]);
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
                    if c.vars.is_empty() {
                        continue;
                    }
                    let (name, len) = name_of(m, c);
                    b.if_(l(*some), |b| {
                        let f = frame(b, *ci);
                        let r = b.call_fn(&encode_name(*ci), vec![l(f)], &[ValTy::I32, ValTy::I32]);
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
