//! Another handle's units, on a host that keeps instances (`guest.instances`): what
//! the core's lowering asks a backend for when a script reaches past its own carrier.
//!
//! The checker already types reaching another carrier's unit: `other.Health?` is the
//! unit on that carrier or none, `if let h = other.Health? { … }` and `with Health`
//! narrow to it. Through the narrowed unit `h.hp` reads a `pub var` and
//! `h.hit(by: 2)` calls a `pub fn`; through a narrowed carrier
//! (`if let p: Entity with Health = other`) `p.Health.hp = 3` and `+=` write one,
//! through the setter the checker makes. Lowering makes each a call of an entry the
//! backend provides; this module provides them, from the host's `guest.instances`
//! alone:
//!
//! | Entry | What it does here |
//! |---|---|
//! | `patina.has.<Unit>(handle) -> bool` | asks the host for the unit's bytes on the handle: there, or not |
//! | `patina.remote.<Unit.fn>(handle, id, params…) -> results` | a run of its own inside the caller's: the handle's units loaded into fresh frames, the function run on them, what changed given back |
//! | `patina.guard.remote.<Unit.fn>(own, target) -> bool` | whether the caller's frames go to the host around the call ([`crate::guards`]) |
//! | `patina.frames.flush` / `.reload` | the caller's frames given to the host, and read again ([`super::keep::flush_fns`]) |
//! | `patina.query.unit.<Unit>(…) -> list` | `world.all(Unit)`: every handle the host's `guest.instances.all` names |
//! | `patina.bulk.<Unit.var#get>(rows, n) -> values` | a list operation's read of one `pub var` on each entity, through the getter's entry |
//!
//! **A target that has gone.** Code proves a carrier has the unit before it reaches
//! it: the checker refuses `other.Health.hit()` until `other` is narrowed, and the
//! narrowing is the host's answer at that moment, so a despawned carrier, or one
//! without the unit, takes the `else` arm. If the unit goes after that (the same run
//! despawned the entity, or the host removed the script), the call does what a run
//! does for a unit its handle doesn't carry: it runs on a fresh copy at its starting
//! values, which is never saved. Reads give the starting values, writes go nowhere,
//! and nothing traps, as a host call on a gone carrier is harmless.
//!
//! **A handle kept in a var.** `var target: Entity? = none` keeps the host's handle
//! between runs as it is ([`kept_carrier_fns`]): a generic host's handle is its
//! lasting id. One kept after its carrier went comes back as itself, and the host's
//! answers for it say it has gone (`load` gives none, so `target.Health?` is none).
//!
//! **What a call onto a unit may not do.** Its code runs on another handle inside
//! the caller's run, so it may not wait or start a task (the paused calls it would
//! make would be the caller's), and may not `emit` (what it raised would be heard on
//! the caller's handle). Either is refused at link, naming the function. Another
//! mod's unit is reached through the host instead ([`super::calls`]), on a host that
//! names `guest.mods`.
//!
//! **What the checker refuses first.** The backend's limits
//! ([`patina_sema::limits`], from [`super::limits`]) tell the checker what of this a
//! host can't carry, so a script is told at the line it wrote: on a host that keeps
//! no instances, reaching another carrier's unit at all (P0984); on one whose
//! instances name no `all`, `world.all` (P0989); finding by distance, on any (P0989).
//! The refusals here stay as a second line, for a case the checker missed (P0990).

use std::collections::{BTreeMap, BTreeSet};

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::lower::{HANDLER_PREFIX, START_TASK, task_rt};
use patina_ir::{
    BinOp, Callee, Expr, Function, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};
use patina_sema::UnitSig;

use super::keep::{self, Keeping, Record, Scope, Tasks};
use super::paused::Paused;
use crate::{guards, scan};

const REMOTE: &str = "patina.remote.";
const GUARD: &str = "patina.guard.remote.";
const HAS: &str = "patina.has.";
const QUERY: &str = "patina.query.unit.";
const BULK: &str = "patina.bulk.";
/// The core task runtime's entries: code that calls one waits.
const TASK_RT: &str = "patina.task.";

/// `patina.generic.all(unit, unit_len) -> (rows, n)`: every handle that carries the
/// unit, as the host's `guest.instances.all` names them, in a list of entities.
const ALL: &str = "patina.generic.all";

/// What the entries are made from: where state is kept, the mod's units and their
/// frames, its paused calls, and the function that makes a run's frames.
pub(super) struct Reach<'a> {
    pub keeping: &'a Keeping<'a>,
    pub units: &'a [UnitSig],
    pub layouts: &'a [FrameLayout],
    pub paused: Option<&'a Paused<'a>>,
    /// The function that makes a run's frame table, fresh.
    pub frames: &'a str,
}

/// The entries `m`'s code calls of other handles' units, made; and the imports they
/// call. Nothing when its code reaches no other handle. Refused, with the reason,
/// on a host of singletons (it has no other handles), for a function that waits, starts a task or raises an event, and for `world.all`
/// with `within:`.
pub(super) fn functions(
    m: &mut Module,
    r: &Reach<'_>,
) -> Result<(Vec<Function>, Vec<patina_ir::Import>), String> {
    let called = Called::of(m);
    if called.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let Some((calls, record)) = r.keeping.by_host() else {
        // A call into another mod is guarded as any remote call is; on a host of
        // singletons its guard always says no, and the frames stay where they are.
        if called.only_frames() {
            return Ok((frames_kept_fns(), Vec::new()));
        }
        return Err(
            "the mod's code reaches a unit on another carrier, and this host \
             keeps one copy of each unit: it names no `guest.instances` to keep one per \
             carrier"
                .into(),
        );
    };
    let graph = Graph::of(m);
    let mut out = Vec::new();
    let mut imports = Vec::new();
    // A bulk read goes through its getter's entry.
    let mut remote = called.remote.clone();
    remote.extend(called.bulk.iter().cloned());
    for q in &remote {
        let (ci, f) = callee(m, r.units, q)?;
        graph.refuse_what_cant_run_inside(q)?;
        out.push(remote_entry(m, r, record, ci, q, &f));
    }
    for q in &called.guard {
        out.push(guards::remote_guard_fn(
            &format!("{GUARD}{q}"),
            !graph.reaches_out(q),
        ));
    }
    if called.frames {
        out.extend(keep::flush_fns(m, record, r.units, r.paused));
    }
    for name in &called.has {
        out.push(has_fn(m, name));
    }
    if !called.query.is_empty() {
        let Some(all) = &calls.all else {
            return Err(format!(
                "the mod's code finds every carrier of `{}` (`world.all`), and this host \
                 names no `guest.instances.all` that lists them",
                called.query[0]
            ));
        };
        if graph.region {
            return Err(
                "`world.all(…, within:, of:)` finds by distance, and a generic \
                 host knows no carrier's place: find them all and measure each"
                    .into(),
            );
        }
        out.push(all_glue(all));
        imports.push(all.import());
        for name in &called.query {
            out.push(query_fn(m, name));
        }
    }
    for q in &called.bulk {
        let (_, f) = callee(m, r.units, q)?;
        out.push(bulk_fn(q, &f));
    }
    Ok((out, imports))
}

/// The entries a module's code calls, by what each is about.
#[derive(Default)]
struct Called {
    /// `patina.remote.<q>`: each `q`.
    remote: BTreeSet<String>,
    /// `patina.guard.remote.<q>`: each `q`.
    guard: BTreeSet<String>,
    /// `patina.has.<Unit>`: each unit's name.
    has: BTreeSet<String>,
    /// `patina.query.unit.<Unit>`: each unit's name.
    query: Vec<String>,
    /// `patina.bulk.<getter>`: each getter.
    bulk: BTreeSet<String>,
    /// Whether it flushes or reloads the run's frames.
    frames: bool,
}

impl Called {
    fn of(m: &Module) -> Called {
        // Another mod's (`belts::Belt.fast`) are the call ABI's ([`super::calls`]).
        let set = |p: &str| -> BTreeSet<String> {
            scan::called_with_prefix(m, p)
                .into_iter()
                .filter(|q| !q.contains("::"))
                .collect()
        };
        Called {
            remote: set(REMOTE),
            guard: set(GUARD),
            has: set(HAS),
            query: scan::called_with_prefix(m, QUERY),
            bulk: set(BULK),
            frames: scan::module_calls(m, patina_ir::FLUSH_FRAMES)
                || scan::module_calls(m, patina_ir::RELOAD_FRAMES),
        }
    }

    /// Whether the module only flushes and reloads the run's frames around a call:
    /// a call into another mod's, whose guard says no.
    fn only_frames(&self) -> bool {
        self.frames
            && self.remote.is_empty()
            && self.guard.is_empty()
            && self.has.is_empty()
            && self.query.is_empty()
            && self.bulk.is_empty()
    }

    fn is_empty(&self) -> bool {
        self.remote.is_empty()
            && self.guard.is_empty()
            && self.has.is_empty()
            && self.query.is_empty()
            && self.bulk.is_empty()
            && !self.frames
    }
}

/// The callee of `patina.remote.<q>`: its unit's index, and its lowered function's
/// signature. Another mod's unit's (`mod::Unit.fn`) are the call ABI's
/// ([`super::calls`]), never asked here.
fn callee(m: &Module, units: &[UnitSig], q: &str) -> Result<(usize, Function), String> {
    let ci = units
        .iter()
        .position(|u| u.fns.iter().any(|f| f.qualified == q))
        .ok_or_else(|| {
            format!("the mod's code calls `{q}` on another carrier, and no unit has it")
        })?;
    let f = m
        .function(q)
        .ok_or_else(|| format!("`{q}` has no body in the module"))?;
    Ok((
        ci,
        Function::new(&f.name, f.params.clone(), f.results.clone()),
    ))
}

/// Who calls whom among the module's functions, which raise an event, and whether a
/// `world.all` asks for a region.
struct Graph {
    calls: BTreeMap<String, BTreeSet<String>>,
    emits: BTreeSet<String>,
    /// A `world.all` with `within:` and `of:`, whose first value lowering passes
    /// as 1.
    region: bool,
}

impl Graph {
    fn of(m: &Module) -> Graph {
        let mut calls = BTreeMap::new();
        let mut emits = BTreeSet::new();
        let mut region = false;
        for f in &m.functions {
            let mut to = BTreeSet::new();
            scan::each_inst(&f.body, &mut |i| match i {
                Inst::Call {
                    callee: Callee::Func(name),
                    args,
                    ..
                } => {
                    if name.starts_with(QUERY) && args.first() != Some(&Operand::I32(0)) {
                        region = true;
                    }
                    to.insert(name.clone());
                }
                Inst::Emit { .. } => {
                    emits.insert(f.name.clone());
                }
                _ => {}
            });
            calls.insert(f.name.clone(), to);
        }
        Graph {
            calls,
            emits,
            region,
        }
    }

    /// Every function `from`'s code may call, `from` too.
    fn reach(&self, from: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![from.to_string()];
        while let Some(f) = todo.pop() {
            if let Some(to) = self.calls.get(&f) {
                todo.extend(to.iter().filter(|t| !seen.contains(*t)).cloned());
            }
            seen.insert(f);
        }
        seen
    }

    /// Refused: a function called on another handle's unit whose code waits, starts a
    /// task or raises an event (the module docs say why).
    fn refuse_what_cant_run_inside(&self, q: &str) -> Result<(), String> {
        let reach = self.reach(q);
        let why = if reach
            .iter()
            .any(|f| f.starts_with(TASK_RT) || f == START_TASK)
        {
            "waits or starts a task"
        } else if reach.iter().any(|f| self.emits.contains(f)) {
            "raises an event"
        } else {
            return Ok(());
        };
        Err(format!(
            "`{q}` is called on another carrier's unit, and its code {why}: a call \
             onto another carrier runs inside the caller's run, so it can't"
        ))
    }

    /// Whether `q`'s code reaches another carrier's unit itself, so it may come back
    /// to its caller's.
    fn reaches_out(&self, q: &str) -> bool {
        self.reach(q)
            .iter()
            .any(|f| f.starts_with(REMOTE) || f.starts_with(BULK))
    }
}

/// `patina.remote.<q>(target, target_id, params…) -> results`: `q` run on the
/// target's units, in a run of its own inside the caller's (the module docs). The
/// target's attached units are loaded into fresh frames, with their paused calls
/// kept as they are; `q` runs; when it didn't fail, what changed goes back to the
/// host. The caller's run record is put back after.
fn remote_entry(
    m: &mut Module,
    r: &Reach<'_>,
    record: Record,
    ci: usize,
    q: &str,
    f: &Function,
) -> Function {
    let params = &f.params[HANDLER_PREFIX.len()..];
    let mut ps = vec![ValTy::I64, ValTy::I64];
    ps.extend_from_slice(params);
    let mut b = FnBuilder::new(format!("{REMOTE}{q}"), ps, f.results.clone());
    let (target, target_id) = (b.param(0), b.param(1));
    let callers = b.set(ValTy::I32, Expr::Op(Operand::Global(record.at)));
    let ctx = b.call_fn(r.frames, vec![], &[ValTy::I32])[0];
    let handle = l(target);
    let scope = Scope {
        ctx,
        handle: &handle,
        units: r.units,
        layouts: r.layouts,
        paused: r.paused,
        tasks: Tasks::Kept,
    };
    let started = r.keeping.begin(&mut b, m, &scope);
    let mut args = vec![l(ctx), l(target), l(target_id)];
    args.extend((0..params.len()).map(|i| l(b.param(2 + i))));
    let out = b.call_fn(q, args, &f.results);
    let fails = r.units[ci]
        .fns
        .iter()
        .find(|x| x.qualified == q)
        .is_some_and(|x| x.fails.is_some());
    // A failed call changed nothing: its frames are dropped.
    let ok = match fails {
        true => b.bin32(BinOp::Eq, l(out[0]), i32c(-1)),
        false => b.set(ValTy::I32, Expr::Op(i32c(1))),
    };
    b.if_(l(ok), |b| r.keeping.end(b, m, &scope, &started));
    b.emit(Inst::SetGlobal(record.at, l(callers)));
    b.ret(out.into_iter().map(l).collect());
    b.finish()
}

/// [`patina_ir::FLUSH_FRAMES`] and [`patina_ir::RELOAD_FRAMES`] on a host of
/// singletons: the run's frames are the module's own, so neither has anything to do.
fn frames_kept_fns() -> Vec<Function> {
    [patina_ir::FLUSH_FRAMES, patina_ir::RELOAD_FRAMES]
        .into_iter()
        .map(|name| {
            let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![]);
            b.ret(vec![]);
            b.finish()
        })
        .collect()
}

/// The entries that keep an entity a var holds between runs, when the module's
/// state codecs call them ([`task_rt::VAR_FOUND`], [`task_rt::VAR_KEPT`]): a generic
/// host's handle is its lasting id, so what is written is the handle, and what is
/// read is the id written with it.
pub(super) fn kept_carrier_fns(m: &Module) -> Vec<Function> {
    let mut out = Vec::new();
    if scan::module_calls(m, task_rt::VAR_FOUND) {
        let mut b = FnBuilder::new(
            task_rt::VAR_FOUND,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I64],
        );
        b.ret(vec![l(b.param(1))]);
        out.push(b.finish());
    }
    if scan::module_calls(m, task_rt::VAR_KEPT) {
        let mut b = FnBuilder::new(task_rt::VAR_KEPT, vec![ValTy::I64], vec![ValTy::I64]);
        b.ret(vec![l(b.param(0))]);
        out.push(b.finish());
    }
    out
}

/// `patina.has.<Unit>(handle) -> bool`: whether the host holds the unit's state for
/// the handle, as `guest.instances.load` answers.
fn has_fn(m: &mut Module, unit: &str) -> Function {
    let mut b = FnBuilder::new(format!("{HAS}{unit}"), vec![ValTy::I64], vec![ValTy::I32]);
    let (name, len) = data(m, unit);
    let handle = l(b.param(0));
    let r = b.call_fn(keep::LOAD, vec![name, len, handle], &[ValTy::I32; 3]);
    b.ret(vec![l(r[0])]);
    b.finish()
}

/// [`ALL`]: the host's `all(unit: string) -> list<u64>`, its handles made a list of
/// entities, [`patina_ir::ENTITY_BYTES`] a row: the handle, the handle again as its
/// lasting id (a generic host's handle is both), and nothing.
fn all_glue(all: &patina_wasm::abi::CoreSig) -> Function {
    let mut b = FnBuilder::new(ALL, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32; 2]);
    let (unit, unit_len) = (b.param(0), b.param(1));
    let area = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    b.call(
        Callee::Import {
            module: all.module.clone(),
            name: all.name.clone(),
        },
        vec![l(unit), l(unit_len), l(area)],
        &[],
    );
    let handles = b.load(MemTy::I32, l(area), 0);
    let n = b.load(MemTy::I32, l(area), 4);
    let row = patina_ir::ENTITY_BYTES as i32;
    let size = b.bin32(BinOp::Mul, l(n), i32c(row));
    let size = b.bin32(BinOp::Add, l(size), i32c(8));
    let rows = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    each(&mut b, n, |b, i| {
        let from = b.bin32(BinOp::Mul, l(i), i32c(8));
        let from = b.bin32(BinOp::Add, l(handles), l(from));
        let h = b.load(MemTy::I64, l(from), 0);
        let to = b.bin32(BinOp::Mul, l(i), i32c(row));
        let to = b.bin32(BinOp::Add, l(rows), l(to));
        b.store(MemTy::I64, l(to), 0, l(h));
        b.store(MemTy::I64, l(to), 8, l(h));
        b.store(MemTy::I64, l(to), 16, i64c(0));
    });
    b.ret(vec![l(rows), l(n)]);
    b.finish()
}

/// `patina.query.unit.<Unit>(region, within, x, y, z) -> (rows, n)`: every
/// carrier of the unit, as the host lists them ([`ALL`]). A region is refused at
/// link, so its values are never read.
fn query_fn(m: &mut Module, unit: &str) -> Function {
    let params = vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64];
    let mut b = FnBuilder::new(format!("{QUERY}{unit}"), params, vec![ValTy::I32; 2]);
    let (name, len) = data(m, unit);
    let r = b.call_fn(ALL, vec![name, len], &[ValTy::I32; 2]);
    b.ret(vec![l(r[0]), l(r[1])]);
    b.finish()
}

/// `patina.bulk.<getter>(rows, n) -> values`: a `pub var` read on each entity of a
/// list ([`patina_ir::bulk_entry`]), each through the getter's entry. A row of the
/// answer is whether it was read (always: a carrier without the unit reads its
/// starting value, as the getter's entry does), then the var's flat values, eight
/// bytes each.
fn bulk_fn(getter: &str, f: &Function) -> Function {
    let mut b = FnBuilder::new(
        format!("{BULK}{getter}"),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (rows, n) = (b.param(0), b.param(1));
    let width = 8 * (f.results.len() as i32 + 1);
    let size = b.bin32(BinOp::Mul, l(n), i32c(width));
    let size = b.bin32(BinOp::Add, l(size), i32c(8));
    let values = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let results = f.results.clone();
    each(&mut b, n, |b, i| {
        let from = b.bin32(BinOp::Mul, l(i), i32c(patina_ir::ENTITY_BYTES as i32));
        let from = b.bin32(BinOp::Add, l(rows), l(from));
        let h = b.load(MemTy::I64, l(from), 0);
        let id = b.load(MemTy::I64, l(from), 8);
        let r = b.call_fn(&format!("{REMOTE}{getter}"), vec![l(h), l(id)], &results);
        let to = b.bin32(BinOp::Mul, l(i), i32c(width));
        let to = b.bin32(BinOp::Add, l(values), l(to));
        b.store(MemTy::I64, l(to), 0, i64c(1));
        for (k, (v, t)) in r.iter().zip(&results).enumerate() {
            let mem = match t {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            b.store(mem, l(to), 8 + 8 * k as u32, l(*v));
        }
    });
    b.ret(vec![l(values)]);
    b.finish()
}

/// `body` for each `i` from 0 to `n`.
fn each(b: &mut FnBuilder, n: Local, body: impl FnOnce(&mut FnBuilder, Local)) {
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        body(b, i);
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
}

/// A unit's name, as data of the module.
fn data(m: &mut Module, name: &str) -> (Operand, Operand) {
    let d = m.data(name.as_bytes().to_vec());
    (Operand::Data(d), i32c(name.len() as i32))
}
