//! A generic host's link: a mod's lowered bodies, their host calls rewritten into
//! glue, their frames in the module's memory, and the entry export that runs them.

use std::collections::{BTreeMap, BTreeSet};

use patina_backend::{BodyRef, LinkInput, Linked};
use patina_host::BindingId;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{self, FrameLayout};
use patina_ir::{
    Callee, Function, GlobalId, Inst, MemTy, Module, Operand, ValTy, lower::HANDLER_PREFIX, runtime,
};
use patina_sema::{Ty, UnitSig};

use super::{DEBUG_SECTION, GenericBackend};
use crate::{abi, frames, rewrite, scan, start};

/// The compiler, as the module's name section and its debug section name it.
const PRODUCER: &str = concat!("patina ", env!("CARGO_PKG_VERSION"));
/// `patina.generic.frames() -> table`: the frame table, made at the first call.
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
    m.functions.extend(runtime::functions());
    let units = input.components;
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

    let mut used = BTreeSet::new();
    for i in 0..m.functions.len() {
        let body = std::mem::take(&mut m.functions[i].body);
        m.functions[i].body =
            rewrite::rewrite(body, |inst, out| host_inst(be, inst, out, &mut used))?;
    }
    for id in &used {
        let glue = abi::glue(&mut m, &be.plans[id]);
        m.functions.push(glue);
    }

    let table = m.global(0);
    let layouts: Vec<FrameLayout> = units.iter().map(frame::layout).collect();
    let made = frames_fn(&mut m, table, units, &layouts)?;
    m.functions.push(made);
    m.functions.push(frames::new_fn());
    let run = run_fn(&mut m, &entries);
    m.functions.push(run);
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
            keeps_memory: false,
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
        host: Box::new(()),
    })
}

/// A host instruction that holds no others, rewritten onto `out`: a host call into
/// a call of its glue, a fault into a trap (the debug section has its reason).
fn host_inst(
    be: &GenericBackend,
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
/// name (`Greeter.start`, `Greeter.twice`). Other bodies aren't run from outside.
fn entry_name(c: &UnitSig, body: BodyRef) -> Option<String> {
    match body {
        BodyRef::Handler(i) => c.handlers.get(i).map(|h| h.qualified.clone()),
        BodyRef::Fn(i) => c.fns.get(i).map(|f| f.qualified.clone()),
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

/// `patina.generic.frames() -> table`: the frame table (one `i32` a component, its
/// frame's address), made at the first call with each var and setting at its
/// starting value, and kept in `table` from then on. Nothing ever resets the heap,
/// so the frames, and what their vars point at, live as long as the instance.
fn frames_fn(
    m: &mut Module,
    table: GlobalId,
    units: &[UnitSig],
    layouts: &[FrameLayout],
) -> Result<Function, String> {
    let mut b = FnBuilder::new(FRAMES, vec![], vec![ValTy::I32]);
    let made = b.bin32(patina_ir::BinOp::Ne, Operand::Global(table), i32c(0));
    b.if_(l(made), |b| b.ret(vec![Operand::Global(table)]));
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
    b.emit(Inst::SetGlobal(table, l(t)));
    b.ret(vec![l(t)]);
    Ok(b.finish())
}

/// The entry export's function: `run(entry: string) -> s64` as the canonical ABI
/// passes it (the name's bytes and their count). It runs the body of that name
/// about no entity, with every component's frame, and gives back its `int`, or 0.
/// A name that is no body's traps.
fn run_fn(m: &mut Module, entries: &[Entry]) -> Function {
    let mut b = FnBuilder::new(RUN, vec![ValTy::I32, ValTy::I32], vec![ValTy::I64]);
    let (p, n) = (b.param(0), b.param(1));
    let ctx = b.call_fn(FRAMES, vec![], &[ValTy::I32])[0];
    let by_name: BTreeMap<&str, &Entry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();
    for (name, e) in by_name {
        let d = m.data(name.as_bytes().to_vec());
        let is = b.call_fn(
            runtime::STR_EQ,
            vec![l(p), l(n), Operand::Data(d), i32c(name.len() as i32)],
            &[ValTy::I32],
        )[0];
        b.if_(l(is), |b| {
            let args = vec![l(ctx), i64c(0), i64c(0)];
            let r = b.call_fn(&e.function, args, &e.results);
            let answer = if e.gives_int { l(r[0]) } else { i64c(0) };
            b.ret(vec![answer]);
        });
    }
    b.emit(Inst::Trap);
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
        Some(name) => Err(format!(
            "the mod's code calls `{name}`, which the generic backend doesn't provide"
        )),
    }
}
