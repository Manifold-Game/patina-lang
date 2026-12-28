//! Where a generic host's units keep their state between runs, and how a run starts
//! from it and ends by keeping it.
//!
//! Every run makes its frames fresh, at their starting values, and resets the heap
//! when it ends, so the module's memory doesn't grow with the runs. Between runs a
//! unit's state is its vars as bytes ([`crate::state`]), kept in one of two places:
//!
//! - **In the module** ([`Keeping::InModule`]), for a host whose units are
//!   singletons (the toy): every unit's bytes in one blob, in a region of memory the
//!   heap goes around ([`patina_ir::runtime::Kept`]), each a record under the key of
//!   its unit's name ([`state::FIND`]), so another build finds each unit's by name.
//!   The first run loads persisted vars instead; every run after decodes the blob.
//! - **In the host** ([`Keeping::ByHost`]), for a host that runs a copy of each unit
//!   for each handle it is attached to (`guest.instances`): a run for a handle asks
//!   the host for each attached unit's bytes for that handle, and gives back those
//!   that changed. A unit the handle doesn't carry runs on a fresh frame, isn't
//!   saved, and hears no events.
//!
//! On a host that keeps instances, what a run loaded is written down in a **run
//! record** in the heap ([`Record`]): the handle, and for each attached unit whether
//! the handle carries it and the bytes the host last holds of it. A call onto another
//! handle's unit ([`super::remote`]) is a run of its own inside the caller's, with a
//! record of its own; around it the caller's frames go to the host and are read again
//! ([`flush_fns`]), and the record says what to compare and what to read.

use std::collections::BTreeMap;

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::runtime::{self, Kept};
use patina_ir::{BinOp, Callee, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy};
use patina_sema::{HostPrelude, UnitSig};
use patina_wasm::abi::CoreSig;

use super::paused::{self, Paused};
use super::persist::{self, Persist};
use super::releases::{self, Releases};
use super::{GenericBackend, UnitNames};
use crate::{carry, state};

/// `patina.generic.state_load(unit, unit_len, handle) -> (some, bytes, len)`.
pub(super) const LOAD: &str = "patina.generic.state_load";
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
    /// Whether the host sends a carrier's gone notice (`guest.instances.gone`,
    /// [`patina_ir::carrier_gone_key`]).
    pub gone: bool,
    /// The export the host calls to upgrade a carrier's copies an older release
    /// kept (`guest.instances.upgrade`), when it releases new builds.
    pub upgrade: Option<String>,
}

/// Where a module keeps its units' state between runs.
pub(super) enum Keeping<'a> {
    /// In a kept region of its own memory; the persisted vars, the first run's,
    /// from the host's `guest.persist`.
    InModule(Kept, Option<&'a Persist>, &'a Releases),
    /// In the host, by unit and handle; the run in progress written down in its
    /// [`Record`]. Each copy's bytes record the version they were kept at, when the
    /// host releases builds over them ([`Releases::record`]). The host is handed
    /// each unit by its identity (`names`).
    ByHost(&'a InstanceCalls, Record, &'a Releases, &'a UnitNames),
}

/// The run record of a host that keeps instances: where the run in progress keeps
/// what it loaded, so that the caller's frames can go to the host and be read again
/// around a call onto another handle ([`flush_fns`]), and a run's end compares with
/// what the host last holds. The global holds the record's address; a call onto
/// another handle makes a record of its own and puts the caller's back after.
///
/// | Offset | Value |
/// |---|---|
/// | 0 | the handle (`i64`) |
/// | 8 | whether the record's paused calls are the run's own (`i32`, [`Tasks`]) |
/// | 16 + 12 × unit | whether the handle carries the unit, then its bytes and their length (`i32` each) |
#[derive(Clone, Copy, Debug)]
pub(super) struct Record {
    /// The address of the record of the run in progress.
    pub at: GlobalId,
}

impl Record {
    const HANDLE: u32 = 0;
    const OWN_TASKS: u32 = 8;
    const UNITS: u32 = 16;
    const UNIT: u32 = 12;

    /// Where unit `ci`'s entry is in the record.
    fn unit(ci: usize) -> u32 {
        Record::UNITS + Record::UNIT * ci as u32
    }

    /// A fresh record for `units`, about `handle`, made the run in progress.
    fn open(
        b: &mut FnBuilder,
        units: usize,
        handle: &Operand,
        tasks: Tasks,
        at: GlobalId,
    ) -> Local {
        let size = (Record::UNITS + Record::UNIT * units as u32) as i32;
        let rec = b.call_fn(runtime::ALLOC, vec![i32c(size), i32c(8)], &[ValTy::I32])[0];
        b.store(MemTy::I64, l(rec), Record::HANDLE, handle.clone());
        let own = i32c(i32::from(tasks == Tasks::Own));
        b.store(MemTy::I32, l(rec), Record::OWN_TASKS, own);
        b.emit(Inst::SetGlobal(at, l(rec)));
        rec
    }

    /// Unit `ci`'s entry: whether the handle carries it, its bytes, their length.
    fn read(b: &mut FnBuilder, rec: Local, ci: usize) -> [Local; 3] {
        let at = Record::unit(ci);
        [
            b.load(MemTy::I32, l(rec), at),
            b.load(MemTy::I32, l(rec), at + 4),
            b.load(MemTy::I32, l(rec), at + 8),
        ]
    }

    /// Unit `ci`'s entry written.
    fn write(b: &mut FnBuilder, rec: Local, ci: usize, entry: [Operand; 3]) {
        let at = Record::unit(ci);
        let [some, bytes, len] = entry;
        b.store(MemTy::I32, l(rec), at, some);
        b.store(MemTy::I32, l(rec), at + 4, bytes);
        b.store(MemTy::I32, l(rec), at + 8, len);
    }
}

/// The state unit `ci`'s copy held when the run in progress loaded it (the run
/// record at `record`'s address): its vars' bytes and their length, past the length
/// that puts the mod's paused calls after them when its code waits (`waits`,
/// [`decode_unit`]'s layout). `(0, 0)` when the handle doesn't carry the unit, or the
/// bytes say more than they hold.
pub(super) fn loaded_state(
    b: &mut FnBuilder,
    record: GlobalId,
    ci: usize,
    waits: bool,
) -> [Local; 2] {
    let rec = b.set(ValTy::I32, patina_ir::Expr::Op(Operand::Global(record)));
    let [some, bytes, len] = Record::read(b, rec, ci);
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let n = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.if_(l(some), |b| {
        if !waits {
            b.assign(p, patina_ir::Expr::Op(l(bytes)));
            b.assign(n, patina_ir::Expr::Op(l(len)));
            return;
        }
        let room = b.bin32(BinOp::GeS, l(len), i32c(4));
        b.if_(l(room), |b| {
            let vn = b.load(MemTy::I32, l(bytes), 0);
            let rest = b.bin32(BinOp::Sub, l(len), i32c(4));
            let neg = b.bin32(BinOp::LtS, l(vn), i32c(0));
            let over = b.bin32(BinOp::GtS, l(vn), l(rest));
            let wrong = b.bin32(BinOp::Or, l(neg), l(over));
            let fits = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(wrong));
            b.if_(l(fits), |b| {
                let vars = b.bin32(BinOp::Add, l(bytes), i32c(4));
                b.assign(p, patina_ir::Expr::Op(l(vars)));
                b.assign(n, patina_ir::Expr::Op(l(vn)));
            });
        });
    });
    [p, n]
}

/// Whose paused calls a unit's state carries in a run, in a mod whose code waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tasks {
    /// The run's own handle's: read into the task table at the start, written from it
    /// at the end.
    Own,
    /// Another handle's, in a call onto its unit: kept as the host gave them, never
    /// read into the table, and written back as they were.
    Kept,
}

/// What a run's start left for its end: for an instance host, each attached unit's
/// local that says whether the handle carries it, and the run's record.
#[derive(Default)]
pub(super) struct Started {
    carried: BTreeMap<usize, Local>,
    record: Option<Local>,
}

impl Started {
    /// Whether the handle carries unit `ci`: `None` when every unit is a singleton,
    /// which is always there.
    pub(super) fn carried(&self) -> Option<BTreeMap<usize, Local>> {
        match self.carried.is_empty() {
            true => None,
            false => Some(self.carried.clone()),
        }
    }
}

impl<'a> Keeping<'a> {
    /// How `be` keeps state: in the host when it keeps instances, each unit named
    /// to it by its identity in `names`, else in a kept region of `m`'s memory
    /// (whose globals this makes).
    pub(super) fn of(
        be: &'a GenericBackend,
        m: &mut Module,
        releases: &'a Releases,
        names: &'a UnitNames,
    ) -> Keeping<'a> {
        match &be.instances {
            Some(calls) => Keeping::ByHost(calls, Record { at: m.global(0) }, releases, names),
            None => Keeping::InModule(
                Kept {
                    limit: m.global(0),
                    lo: m.global(0),
                    hi: m.global(0),
                },
                be.guest.persist.as_ref(),
                releases,
            ),
        }
    }

    /// The kept region, for a module of singletons.
    pub(super) fn kept(&self) -> Option<Kept> {
        match self {
            Keeping::InModule(k, ..) => Some(*k),
            Keeping::ByHost(..) => None,
        }
    }

    /// Whether the entry is given the handle it runs for.
    pub(super) fn by_handle(&self) -> bool {
        matches!(self, Keeping::ByHost(..))
    }

    /// The host's calls and the run record, for a host that keeps instances.
    pub(super) fn by_host(&self) -> Option<(&'a InstanceCalls, Record)> {
        match self {
            Keeping::ByHost(calls, record, ..) => Some((calls, *record)),
            Keeping::InModule(..) => None,
        }
    }

    /// The runtime's allocator and reset for this keeping, and the functions that
    /// encode and decode each unit's state, the codecs' own, and the host's glue.
    pub(super) fn functions(
        &self,
        units: &[UnitSig],
        layouts: &[FrameLayout],
        prelude: &HostPrelude,
    ) -> Vec<Function> {
        let mut out = match self {
            Keeping::InModule(k, ..) => {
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
            Keeping::ByHost(calls, ..) => {
                let mut fs = runtime::functions();
                fs.extend(host_glue(calls));
                fs
            }
        };
        // The persisted vars' codecs, and the host's store called.
        if let Keeping::InModule(_, Some(p), _) = self {
            out.extend(persist::codec_fns(units, layouts, prelude));
            out.extend(persist::glue(p));
        }
        let releases = match self {
            Keeping::ByHost(_, _, r, _) => Some(*r),
            Keeping::InModule(..) => None,
        };
        for (ci, (c, layout)) in units.iter().zip(layouts).enumerate() {
            let version = releases.and_then(|r| r.record(ci));
            out.push(state::encoder(
                &encode_name(ci),
                c,
                layout,
                prelude,
                version,
            ));
            out.push(state::decoder(&decode_name(ci), c, layout, prelude));
        }
        out.extend(state::runtime_fns());
        out
    }

    /// The host's imports this keeping calls.
    pub(super) fn imports(&self) -> Vec<patina_ir::Import> {
        match self {
            Keeping::InModule(_, persist, _) => persist.map(Persist::imports).unwrap_or_default(),
            Keeping::ByHost(calls, ..) => vec![calls.load.import(), calls.save.import()],
        }
    }

    /// At a run's start, after its frames are made (`ctx`): each unit's state put
    /// into its frame.
    pub(super) fn begin(&self, b: &mut FnBuilder, m: &mut Module, s: &Scope<'_>) -> Started {
        let Scope {
            ctx,
            handle,
            units,
            paused,
            tasks,
        } = *s;
        let frame = |b: &mut FnBuilder, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);
        match self {
            Keeping::InModule(k, persist, releases) => {
                let kept = b.bin32(BinOp::Ne, Operand::Global(k.lo), i32c(0));
                b.if_else(
                    l(kept),
                    |b| {
                        // Each unit's record, by its name's key: a unit the blob
                        // doesn't have (one added since it was saved) starts fresh.
                        for ci in kept_units(units, paused) {
                            let key = i64c(carry::key(&units[ci].name) as i64);
                            let lo = Operand::Global(k.lo);
                            let hi = Operand::Global(k.hi);
                            let r = b.call_fn(state::FIND, vec![lo, hi, key], &[ValTy::I32; 2]);
                            let found = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
                            b.if_(l(found), |b| {
                                let f = frame(b, ci);
                                let tasks = paused.map(|_| Tasks::Own);
                                decode_unit(b, ci, &units[ci], r[0], r[1], f, tasks);
                            });
                        }
                    },
                    // The first run: the persisted vars, from the host, upgraded
                    // where an older release kept them.
                    |b| {
                        if persist.is_some() {
                            for (ci, c) in units.iter().enumerate() {
                                let f = frame(b, ci);
                                persist::load_vars(b, m, f, c);
                            }
                        }
                        releases::upgrade(b, m, ctx, units, releases, *persist);
                    },
                );
                Started::default()
            }
            Keeping::ByHost(_, record, _, names) => {
                let mut started = Started::default();
                let rec = Record::open(b, units.len(), handle, tasks, record.at);
                for (ci, c) in units.iter().enumerate().filter(|(_, c)| c.is_attached()) {
                    let (name, len) = name_of(m, names, c);
                    let r = b.call_fn(LOAD, vec![name, len, handle.clone()], &[ValTy::I32; 3]);
                    let f = frame(b, ci);
                    let has = b.bin32(BinOp::Ne, l(r[2]), i32c(0));
                    let some_bytes = b.bin32(BinOp::And, l(r[0]), l(has));
                    b.if_(l(some_bytes), |b| {
                        let tasks = paused.map(|_| tasks);
                        decode_unit(b, ci, c, r[1], r[2], f, tasks);
                    });
                    Record::write(b, rec, ci, [l(r[0]), l(r[1]), l(r[2])]);
                    started.carried.insert(ci, r[0]);
                }
                started.record = Some(rec);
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
            tasks,
            ..
        } = *s;
        let frame = |b: &mut FnBuilder, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);
        match self {
            Keeping::InModule(k, ..) => {
                // Every unit's bytes, then one blob of them, each a record: its
                // unit's key and its length first.
                let mut parts = Vec::new();
                let total = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
                for ci in kept_units(units, paused) {
                    let f = frame(b, ci);
                    let r = encode_unit(b, ci, &units[ci], f, paused, None);
                    let more = b.bin32(BinOp::Add, l(r[1]), i32c(state::RECORD_HEAD));
                    b.assign(
                        total,
                        patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(total), l(more)),
                    );
                    parts.push((ci, r[0], r[1]));
                }
                let blob = b.call_fn(runtime::ALLOC, vec![l(total), i32c(8)], &[ValTy::I32])[0];
                let q = b.set(ValTy::I32, patina_ir::Expr::Op(l(blob)));
                for (ci, p, n) in parts {
                    b.store(
                        MemTy::I64,
                        l(q),
                        0,
                        i64c(carry::key(&units[ci].name) as i64),
                    );
                    b.store(MemTy::I32, l(q), 8, l(n));
                    let at = b.bin32(BinOp::Add, l(q), i32c(state::RECORD_HEAD));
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
            Keeping::ByHost(.., names) => {
                let Some(rec) = started.record else { return };
                for &ci in started.carried.keys() {
                    let c = &units[ci];
                    if c.vars.is_empty() && paused.is_none() {
                        continue;
                    }
                    let f = frame(b, ci);
                    let saving = Saving {
                        rec,
                        handle,
                        paused,
                        tasks,
                    };
                    save_changed(b, &saving, ci, c, f, name_of(m, names, c));
                }
            }
        }
    }
}

/// Where a run's changed state goes to the host: its record, its handle, and the
/// mod's paused calls with whose they are.
struct Saving<'s> {
    rec: Local,
    handle: &'s Operand,
    paused: Option<&'s Paused<'s>>,
    tasks: Tasks,
}

/// Unit `ci`'s frame `f` given to the host when its bytes differ from what the run
/// record says the host holds, and the record told the new bytes. Nothing when the
/// record says the handle doesn't carry the unit (or no longer does).
fn save_changed(
    b: &mut FnBuilder,
    s: &Saving<'_>,
    ci: usize,
    c: &UnitSig,
    f: Local,
    (name, len): (Operand, Operand),
) {
    let [some, was, was_len] = Record::read(b, s.rec, ci);
    b.if_(l(some), |b| {
        let kept = (s.tasks == Tasks::Kept).then_some((was, was_len));
        let r = encode_unit(b, ci, c, f, s.paused, kept);
        let same = b.call_fn(
            runtime::STR_EQ,
            vec![l(r[0]), l(r[1]), l(was), l(was_len)],
            &[ValTy::I32],
        )[0];
        let changed = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(same));
        b.if_(l(changed), |b| {
            let args = vec![name, len, s.handle.clone(), l(r[0]), l(r[1])];
            b.call_fn(SAVE, args, &[]);
            Record::write(b, s.rec, ci, [l(some), l(r[0]), l(r[1])]);
        });
    });
}

/// `patina.frames.flush(ctx)` ([`patina_ir::FLUSH_FRAMES`]) and
/// `patina.frames.reload(ctx)` ([`patina_ir::RELOAD_FRAMES`]) on a host that keeps
/// instances, around a call onto another handle's unit (`other.Health.hit()`), which
/// may come back to the run's own handle:
///
/// - **flush** gives the host every frame of the run in progress (its record says
///   which handle, and what the host holds) whose bytes changed, so a call that reads
///   this handle's units reads what the run has made of them;
/// - **reload** reads every attached unit's bytes of the handle again into its
///   frame, vars only: the run's own paused calls are in its task table already, and
///   a call onto a unit never starts or ends one ([`super::remote`]). A unit the
///   handle no longer carries (the call despawned it) keeps its frame, and isn't
///   saved at the run's end.
pub(super) fn flush_fns(
    m: &mut Module,
    (record, names): (Record, &UnitNames),
    units: &[UnitSig],
    paused: Option<&Paused<'_>>,
) -> [Function; 2] {
    let attached: Vec<usize> = (0..units.len())
        .filter(|&ci| units[ci].is_attached())
        .collect();
    let frame =
        |b: &mut FnBuilder, ctx: Local, ci: usize| b.load(MemTy::I32, l(ctx), (ci * 4) as u32);

    let mut b = FnBuilder::new(patina_ir::FLUSH_FRAMES, vec![ValTy::I32], vec![]);
    let ctx = b.param(0);
    let rec = b.set(ValTy::I32, patina_ir::Expr::Op(Operand::Global(record.at)));
    let handle = l(b.load(MemTy::I64, l(rec), Record::HANDLE));
    let saving = |tasks| Saving {
        rec,
        handle: &handle,
        paused,
        tasks,
    };
    for &ci in &attached {
        let c = &units[ci];
        if c.vars.is_empty() && paused.is_none() {
            continue;
        }
        let f = frame(&mut b, ctx, ci);
        let name = name_of(m, names, c);
        if paused.is_none() {
            save_changed(&mut b, &saving(Tasks::Own), ci, c, f, name);
            continue;
        }
        // The record's paused calls are the run's own, or another handle's that a
        // call onto its unit keeps as they were.
        let own = b.load(MemTy::I32, l(rec), Record::OWN_TASKS);
        b.if_else(
            l(own),
            |b| save_changed(b, &saving(Tasks::Own), ci, c, f, name.clone()),
            |b| save_changed(b, &saving(Tasks::Kept), ci, c, f, name.clone()),
        );
    }
    b.ret(vec![]);
    let flush = b.finish();

    let mut b = FnBuilder::new(patina_ir::RELOAD_FRAMES, vec![ValTy::I32], vec![]);
    let ctx = b.param(0);
    let rec = b.set(ValTy::I32, patina_ir::Expr::Op(Operand::Global(record.at)));
    let handle = l(b.load(MemTy::I64, l(rec), Record::HANDLE));
    for &ci in &attached {
        let c = &units[ci];
        if c.vars.is_empty() {
            continue;
        }
        let (name, len) = name_of(m, names, c);
        let r = b.call_fn(LOAD, vec![name, len, handle.clone()], &[ValTy::I32; 3]);
        let has = b.bin32(BinOp::Ne, l(r[2]), i32c(0));
        let some_bytes = b.bin32(BinOp::And, l(r[0]), l(has));
        let f = frame(&mut b, ctx, ci);
        b.if_(l(some_bytes), |b| {
            let tasks = paused.map(|_| Tasks::Kept);
            decode_unit(b, ci, c, r[1], r[2], f, tasks);
        });
        Record::write(&mut b, rec, ci, [l(r[0]), l(r[1]), l(r[2])]);
    }
    b.ret(vec![]);
    [flush, b.finish()]
}

/// What a run's start and end work over: its frame table, its handle, the mod's
/// units, and the mod's paused calls, if its code waits.
#[derive(Clone, Copy)]
pub(super) struct Scope<'a> {
    /// The run's frame table.
    pub ctx: Local,
    /// The handle the run is about (0 on a host of singletons).
    pub handle: &'a Operand,
    /// The mod's units.
    pub units: &'a [UnitSig],
    /// The mod's paused calls.
    pub paused: Option<&'a Paused<'a>>,
    /// Whose paused calls the units' state carries: the run's own, or, in a call onto
    /// another handle's unit, that handle's, kept as they are.
    pub tasks: Tasks,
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
/// a mod whose code waits (`tasks` is some), its paused calls after them (the vars' length
/// first, so a unit whose vars changed shape keeps its paused calls) ([`paused`]),
/// read into the task table when they are the run's own ([`Tasks::Own`]).
fn decode_unit(
    b: &mut FnBuilder,
    ci: usize,
    c: &UnitSig,
    at: Local,
    n: Local,
    f: Local,
    tasks: Option<Tasks>,
) {
    let Some(whose) = tasks else {
        b.call_fn(&decode_name(ci), vec![l(at), l(n), l(f)], &[ValTy::I32]);
        return;
    };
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
            if whose == Tasks::Own {
                let tasks = b.bin32(BinOp::Add, l(vars), l(vn));
                let end = b.bin32(BinOp::Add, l(at), l(n));
                b.call_fn(paused::DECODE, vec![i32c(ci as i32), l(tasks), l(end)], &[]);
                b.call_fn(paused::SETTLE, vec![i32c(ci as i32), l(f)], &[]);
            }
        });
    });
}

/// Unit `ci`'s state from its frame `f`, as [`decode_unit`] reads it: its bytes and
/// their length. Its paused calls are the task table's, or, for another handle's
/// unit (`kept`, the bytes the host last held of it), those bytes' own, as they were.
fn encode_unit(
    b: &mut FnBuilder,
    ci: usize,
    c: &UnitSig,
    f: Local,
    paused: Option<&Paused<'_>>,
    kept: Option<(Local, Local)>,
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
    let t = match kept {
        None => b.call_fn(
            paused::ENCODE,
            vec![i32c(ci as i32)],
            &[ValTy::I32, ValTy::I32],
        ),
        Some((was, was_len)) => kept_tasks(b, was, was_len).to_vec(),
    };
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

/// The paused calls' section of a unit's state bytes (`was`, `was_len` long), as
/// [`decode_unit`] reads it: after the vars' length and the vars. Empty when the
/// bytes hold none, or say more than they hold.
fn kept_tasks(b: &mut FnBuilder, was: Local, was_len: Local) -> [Local; 2] {
    let at = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let n = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let room = b.bin32(BinOp::GeS, l(was_len), i32c(4));
    b.if_(l(room), |b| {
        let vn = b.load(MemTy::I32, l(was), 0);
        let rest = b.bin32(BinOp::Sub, l(was_len), i32c(4));
        let neg = b.bin32(BinOp::LtS, l(vn), i32c(0));
        let over = b.bin32(BinOp::GtS, l(vn), l(rest));
        let wrong = b.bin32(BinOp::Or, l(neg), l(over));
        let fits = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(wrong));
        b.if_(l(fits), |b| {
            let start = b.bin32(BinOp::Add, l(was), i32c(4));
            let start = b.bin32(BinOp::Add, l(start), l(vn));
            b.assign(at, patina_ir::Expr::Op(l(start)));
            let left = b.bin32(BinOp::Sub, l(rest), l(vn));
            b.assign(n, patina_ir::Expr::Op(l(left)));
        });
    });
    [at, n]
}

/// One of the mod's own units, as the host knows it: its identity (`names`), as
/// data of the module.
fn name_of(m: &mut Module, names: &UnitNames, c: &UnitSig) -> (Operand, Operand) {
    super::identity::data(m, &names.own(c))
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
