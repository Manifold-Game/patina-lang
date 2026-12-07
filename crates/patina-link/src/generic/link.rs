//! A generic host's link: a mod's lowered bodies, their host calls rewritten into
//! glue, their frames in the module's memory, and the entry export that runs them.

use std::collections::{BTreeMap, BTreeSet};

use patina_backend::{BodyRef, LinkInput, Linked};
use patina_host::BindingId;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{self, FrameLayout};
use patina_ir::{
    Callee, Function, Inst, MemTy, Module, Operand, ValTy, lower::HANDLER_PREFIX, runtime,
};
use patina_sema::{Ty, UnitSig};

use super::events::Events;
use super::keep::Keeping;
use super::{DEBUG_SECTION, GenericBackend, guest, undo};
use crate::{abi, frames, rewrite, scan, start};

/// The compiler, as the module's name section and its debug section name it.
const PRODUCER: &str = concat!("patina ", env!("CARGO_PKG_VERSION"));
/// `patina.generic.frames() -> table`: the frame table, made fresh for each run.
const FRAMES: &str = "patina.generic.frames";
/// The entry export's function.
const RUN: &str = "patina.generic.run";

/// A body the entry export runs: its name, its function, and whether it gives
/// back an `int` (else nothing, or a value the entry doesn't give back).
struct Entry {
    name: String,
    function: String,
    results: Vec<ValTy>,
    gives_int: bool,
}

pub(super) fn link(be: &GenericBackend, input: &LinkInput<'_>) -> Result<Linked, String> {
    let mut m = Module::new();
    m.files = input.files.clone();
    let units = input.components;
    guest::check_persisted(units, be.guest.persist.as_ref())?;
    crate::state::check(units)?;
    let keeping = Keeping::of(be, &mut m);
    let mut entries = Vec::new();
    let mut source = BTreeSet::new();
    for (ci, body, lowered) in &input.bodies {
        let f = &lowered.function;
        if !lowered.sites_wait.is_empty() {
            return Err(format!(
                "`{}` waits: the generic backend runs no code that waits yet",
                f.name
            ));
        }
        m.add_lowered(lowered);
        source.insert(f.name.clone());
        if let Some(name) = entry_name(&units[*ci], *body)
            && f.params.len() == HANDLER_PREFIX.len()
        {
            entries.push(Entry {
                name,
                function: f.name.clone(),
                results: f.results.clone(),
                gives_int: f.results == [ValTy::I64] && body_gives_int(&units[*ci], *body),
            });
        }
    }

    // What the host's `guest` section routes through its members, and the event
    // queue, are made before the rewrite: their host calls are rewritten with the
    // bodies'.
    let prints = guest::print_fns(&m, be.guest.print);
    m.functions.extend(prints);
    let events = Events::of(&mut m, units, &input.bodies);
    m.functions.extend(events.emit_fns());
    m.functions.extend(events.nested_fns());
    let layouts: Vec<FrameLayout> = units.iter().map(frame::layout).collect();
    m.functions.extend(keeping.functions(units, &layouts));
    m.imports.extend(keeping.imports());
    let made = frames_fn(&mut m, units, &layouts)?;
    m.functions.push(made);
    m.functions.push(frames::new_fn());
    m.functions.extend(undo::frame_saves(&layouts));
    let run = run_fn(&mut m, be, &keeping, &entries, &events, units, &layouts);
    m.functions.push(run);
    super::traits::trait_fns(&mut m, input.prelude)?;

    let mut used = BTreeSet::new();
    for i in 0..m.functions.len() {
        let body = std::mem::take(&mut m.functions[i].body);
        m.functions[i].body = rewrite::rewrite(body, |inst, out| {
            host_inst(be, &events, inst, out, &mut used)
        })?;
    }
    for id in &used {
        let glue = abi::glue(&mut m, &be.plans[id]);
        m.functions.push(glue);
    }
    m.exports.push(patina_ir::Export {
        name: be.entry.clone(),
        func: RUN.into(),
    });
    m.exports.push(patina_ir::Export {
        name: runtime::REALLOC.into(),
        func: runtime::REALLOC.into(),
    });

    crate::finish::finish(
        &mut m,
        crate::finish::Finish {
            inline: &source,
            keeps_memory: matches!(keeping, Keeping::InModule(..)),
        },
    );
    provided(&m)?;
    let core = patina_wasm::assemble(
        &m,
        &patina_wasm::AssembleOptions {
            producer: PRODUCER,
            debug_section: DEBUG_SECTION,
        },
    )?;
    let component = patina_wasm::component::componentize(&core.bytes, &be.resolve, be.world)?;
    Ok(Linked {
        component,
        core: core.bytes,
        data_files: Vec::new(),
        pir: m,
        replicated_parts: Vec::new(),
        host: Box::new(super::GenericLinked {
            units: units.to_vec(),
        }),
    })
}

/// A host instruction that holds no others, rewritten onto `out`: a host call into
/// a call of its glue, a fault into a trap (the debug section has its reason).
fn host_inst(
    be: &GenericBackend,
    events: &Events,
    i: Inst,
    out: &mut Vec<Inst>,
    used: &mut BTreeSet<BindingId>,
) -> Result<(), String> {
    match i {
        Inst::HostCall {
            binding,
            args,
            results,
        } => {
            let plan = be.plans.get(&binding).ok_or_else(|| {
                let name = be
                    .prelude
                    .all_members()
                    .find(|m| m.id == binding)
                    .map_or_else(|| format!("binding {}", binding.0), |m| m.name.clone());
                format!("`{name}` has no host function the generic backend calls")
            })?;
            used.insert(binding);
            out.push(Inst::Call {
                callee: Callee::Func(plan.glue.clone()),
                args,
                results,
            });
        }
        Inst::Fault { .. } => out.push(Inst::Trap),
        // Heard after the run, by the handlers that hear it.
        Inst::Emit {
            component: unit,
            event,
            args,
            ..
        } => out.push(events.emit(&unit, &event, args)),
        // A nested run: what it raised is dropped when it fails.
        i @ (Inst::RunBegin | Inst::RunEnd { .. }) => events.nested(i, out),
        Inst::HostOp { op, .. } => {
            return Err(format!(
                "the generic backend has no host op `{}`: the host would answer it",
                op.name
            ));
        }
        Inst::Conserved { .. } => {
            return Err("the generic backend keeps no conserved values".into());
        }
        other => out.push(other),
    }
    Ok(())
}

/// What the entry export names a body by: a handler's or a function's qualified
/// name (`Greeter.start`, `Greeter.twice`); a timer's code (`on tick`, `on every
/// 3t`), which is a function of the handler's, by its handler's (`Greeter.tick`).
/// Other bodies aren't run from outside.
fn entry_name(c: &UnitSig, body: BodyRef) -> Option<String> {
    match body {
        BodyRef::Handler(i) => c.handlers.get(i).map(|h| h.qualified.clone()),
        BodyRef::Fn(i) => {
            let f = c.fns.get(i)?;
            match f.timer {
                Some(h) => c.handlers.get(h).map(|h| h.qualified.clone()),
                None => Some(f.qualified.clone()),
            }
        }
        _ => None,
    }
}

/// Whether the body gives back an `int` that can't fail.
fn body_gives_int(c: &UnitSig, body: BodyRef) -> bool {
    match body {
        BodyRef::Fn(i) => c
            .fns
            .get(i)
            .is_some_and(|f| f.ret == Ty::Int && f.fails.is_none()),
        _ => false,
    }
}

/// `patina.generic.frames() -> table`: the frame table (one `i32` a unit, its
/// frame's address), made for a run with each var and setting at its starting
/// value. What a unit's vars held after the last run is put in by the keeping
/// ([`Keeping::begin`]).
fn frames_fn(
    m: &mut Module,
    units: &[UnitSig],
    layouts: &[FrameLayout],
) -> Result<Function, String> {
    let mut b = FnBuilder::new(FRAMES, vec![], vec![ValTy::I32]);
    let size = (units.len().max(1) * 4) as i32;
    let t = b.call_fn(frames::NEW, vec![i32c(size)], &[ValTy::I32])[0];
    for (ci, (c, layout)) in units.iter().zip(layouts).enumerate() {
        let f = b.call_fn(frames::NEW, vec![i32c(layout.size as i32)], &[ValTy::I32])[0];
        for (i, v) in c.vars.iter().enumerate() {
            start::store(&mut b, m, f, layout.var(i).offset, v.ty, &v.init, None)
                .map_err(|e| format!("`{}.{}`: {e}", c.name, v.name))?;
        }
        for (i, s) in c.settings.iter().enumerate() {
            start::store(&mut b, m, f, layout.setting(i).offset, s.ty, &s.init, None)
                .map_err(|e| format!("`{}.{}`: {e}", c.name, s.name))?;
        }
        b.store(MemTy::I32, l(t), (ci * 4) as u32, l(f));
    }
    b.ret(vec![l(t)]);
    Ok(b.finish())
}

/// The entry export's function: `run(entry: string) -> s64` as the canonical ABI
/// passes it (the name's bytes and their count), and the handle after them on a
/// host of instances. It makes the run's frames and puts each unit's state in
/// ([`Keeping::begin`]); runs the body of that name about the handle (0 on a host
/// of singletons); then the handlers of the events the run raised
/// ([`Events::hear_all`]); then saves the persisted vars and keeps each unit's
/// state ([`Keeping::end`]), and resets the heap. It gives back the body's `int`,
/// or 0. A name that is no body's traps.
fn run_fn(
    m: &mut Module,
    be: &GenericBackend,
    keeping: &Keeping<'_>,
    entries: &[Entry],
    events: &Events,
    units: &[UnitSig],
    layouts: &[FrameLayout],
) -> Function {
    let mut params = vec![ValTy::I32, ValTy::I32];
    if keeping.by_handle() {
        params.push(ValTy::I64);
    }
    let mut b = FnBuilder::new(RUN, params, vec![ValTy::I64]);
    let (p, n) = (b.param(0), b.param(1));
    let handle = match keeping.by_handle() {
        true => l(b.param(2)),
        false => i64c(0),
    };
    events.clear(&mut b);
    let ctx = b.call_fn(FRAMES, vec![], &[ValTy::I32])[0];
    let started = keeping.begin(&mut b, m, ctx, &handle, units, layouts);
    let answer = b.local(ValTy::I64);
    let by_name: BTreeMap<&str, &Entry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();
    // Each name compared in turn; the one that matches runs, and none matching
    // traps.
    let ran = b.local(ValTy::I32);
    for (name, e) in by_name {
        let d = m.data(name.as_bytes().to_vec());
        let is = b.call_fn(
            runtime::STR_EQ,
            vec![l(p), l(n), Operand::Data(d), i32c(name.len() as i32)],
            &[ValTy::I32],
        )[0];
        b.if_(l(is), |b| {
            let args = vec![l(ctx), handle.clone(), handle.clone()];
            let r = b.call_fn(&e.function, args, &e.results);
            let v = if e.gives_int { l(r[0]) } else { i64c(0) };
            b.assign(answer, patina_ir::Expr::Op(v));
            b.assign(ran, patina_ir::Expr::Op(i32c(1)));
        });
    }
    let missed = b.bin32(patina_ir::BinOp::Eq, l(ran), i32c(0));
    b.if_(l(missed), |b| b.emit(Inst::Trap));
    let carried = started.carried();
    events.hear_all(&mut b, l(ctx), &handle, carried.as_ref());
    guest::save_persisted(&mut b, m, ctx, units, layouts, be.guest.persist.as_ref());
    keeping.end(&mut b, m, ctx, &handle, units, &started);
    b.call_fn(runtime::RESET, vec![], &[]);
    b.ret(vec![l(answer)]);
    b.finish()
}

/// That every function the module calls is defined: a call of something only a
/// host's own backend provides (a task's runtime, an event's wait) is the mod's
/// link error, with its name.
fn provided(m: &Module) -> Result<(), String> {
    let defined: BTreeSet<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
    let mut missing = BTreeSet::new();
    for f in &m.functions {
        scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
                && !defined.contains(name.as_str())
            {
                missing.insert(name.clone());
            }
        });
    }
    match missing.into_iter().next() {
        None => Ok(()),
        Some(name) if name.starts_with(patina_ir::PRINT) => Err(
            "the mod's code prints, and this host names nowhere to print (`host.json`'s `guest.print`)"
                .into(),
        ),
        Some(name) => Err(format!(
            "the mod's code calls `{name}`, which the generic backend doesn't provide"
        )),
    }
}
