//! A generic host's link: a mod's lowered bodies, their host calls rewritten into
//! glue, their frames in the module's memory, and the entry export that runs them.

use std::collections::{BTreeMap, BTreeSet};

use patina_backend::{BodyRef, LinkInput, Linked};
use patina_host::BindingId;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{self, FrameLayout};
use patina_ir::lower::{HANDLER_PREFIX, Lowered, task_rt};
use patina_ir::{Callee, Function, Inst, Local, MemTy, Module, Operand, ValTy, runtime};
use patina_sema::{Ty, UnitSig};

use super::events::{self, Events};
use super::keep::{self, Keeping, Tasks};
use super::paused::{self, Paused};
use super::releases::{self, Releases};
use super::{
    DEBUG_SECTION, GenericBackend, UnitNames, calls, find, guest, ledger, remote, transactions,
    undo,
};
use crate::{abi, frames, rewrite, scan, start};

/// The compiler, as the module's name section and its debug section name it.
const PRODUCER: &str = concat!("patina ", env!("CARGO_PKG_VERSION"));
/// `patina.generic.frames() -> table`: the frame table, made fresh for each run.
const FRAMES: &str = "patina.generic.frames";
/// The entry export's function.
const RUN: &str = "patina.generic.run";
/// The resume export's function (`guest.tasks.resume`).
const RESUME: &str = "patina.generic.resume";
/// The fire export's function (`guest.fire`).
const FIRE: &str = "patina.generic.fire";
/// The serve export's function (`guest.mods.serve`).
const SERVE_EXPORT: &str = "patina.generic.serve.export";
/// The hear export's function (`guest.mods.hear`).
const HEAR_EXPORT: &str = "patina.generic.hear.export";
/// The deliver export's function (`guest.tasks.signals.deliver`).
const DELIVER_EXPORT: &str = "patina.generic.deliver.export";
/// The upgrade export's function (`guest.instances.upgrade`).
const UPGRADE_EXPORT: &str = "patina.generic.upgrade.export";

/// The snapshot's load export when the mod waits: the state put back, then the
/// host told when the loaded paused calls are next due.
const LOAD_TOLD: &str = "patina.generic.state.load.told";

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
    let units = input.units;
    super::persist::check(units, be.guest.persist.as_ref(), be.ledger.is_some())?;
    crate::state::check(units, be.ledger.is_some())?;
    let releases = Releases::of(input, be.releasing());
    // Each unit the code names, as the host knows it: by its identity.
    let names = UnitNames::of(input.mod_id, units, input.foreign);
    let keeping = Keeping::of(be, &mut m, &releases, &names);
    let layouts: Vec<FrameLayout> = units.iter().map(frame::layout).collect();
    let lowered: Vec<&Lowered> = input.bodies.iter().map(|(_, _, lw)| *lw).collect();
    let mut entries = Vec::new();
    let mut source = BTreeSet::new();
    for (ci, body, lowered) in &input.bodies {
        let f = &lowered.function;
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
    let prints = guest::print_fns(&mut m, be.guest.print);
    m.functions.extend(prints);
    let signals = be.tasks.as_ref().and_then(|t| t.signals.as_ref());
    let between = events::EventsBetween {
        mod_id: input.mod_id,
        foreign: input.foreign,
        carried: be.mods.raise.is_some(),
        signals: signals.is_some(),
        wide: input.wide_things,
    };
    let mut events = Events::of(&mut m, units, &input.bodies, input.prelude, &between);
    if !events.can_be_heard() {
        return Err(
            "a handler of an event, and the host names no `guest.mods.raise` and `hear` to run it"
                .into(),
        );
    }
    m.functions.extend(events.emit_fns());
    m.functions.extend(events.nested_fns());
    m.functions.extend(events.decoders());
    // A wait on another carrier's event waits for a signal, on a host that keeps
    // instances and carries answers ([`paused`]'s `waits`).
    let carrier_keys = match (keeping.by_handle(), signals) {
        (true, Some(_)) => events.carrier_waits(&m),
        _ => Vec::new(),
    };
    // A wait for a dependency's event waits for the signal its raising run sends.
    let mod_keys = events.mod_wait_keys();
    // Code that waits for another mod's call waits for its answer's key, and one
    // that waits on another carrier's event, or another mod's, for its signal.
    let signalled = !carrier_keys.is_empty() || !mod_keys.is_empty();
    let answers = scan::module_calls(&m, task_rt::ON_SIGNAL) || signalled;
    let mut paused = Paused::of(
        &mut m,
        be.tasks.as_ref(),
        keeping.by_handle(),
        units,
        &layouts,
        &lowered,
        events.waited_len(answers),
        answers,
    )?;
    // A host that sends gone notices ends a wait on a carrier that goes away.
    let gone = signalled && be.instances.as_ref().is_some_and(|i| i.gone);
    if let Some(p) = paused.as_mut() {
        p.carrier_keys.clone_from(&carrier_keys);
        p.mod_keys.clone_from(&mod_keys);
        p.gone = gone;
    }
    // A run sends on a carrier's key what some pause waits for there: its own
    // units' events waited for on another carrier, and every event it tells other
    // mods, which theirs may wait for.
    let sends_events = signalled || events.tells_waiters();
    // What an upgrade reads of an older copy: from the host's store, or from the
    // copy the run loaded, whose layout depends on whether the mod's code waits.
    let copy_at = keeping.by_host().map(|(_, record)| releases::CopyAt {
        record: record.at,
        waits: paused.is_some(),
    });
    let upgrades = releases::functions(&mut m, units, be.releasing(), copy_at, input.prelude);
    m.functions.extend(upgrades);
    m.functions
        .extend(keeping.functions(units, &layouts, input.prelude));
    m.imports.extend(keeping.imports());
    if let Some(p) = &paused {
        let fs = p.functions(&mut m);
        m.functions.extend(fs);
        m.imports.extend(p.imports());
    }
    let made = frames_fn(&mut m, units, &layouts)?;
    m.functions.push(made);
    m.functions.push(frames::new_fn());
    m.functions.extend(undo::frame_saves(&layouts));
    if scan::module_calls(&m, patina_ir::SHARE_FRAMES) {
        m.functions.push(patina_ir::maps::share_frames(&layouts));
    }
    // What code calls of other mods and of traits, and what serves other mods'
    // calls: before the entries of other carriers' units, which a call through a
    // trait onto the mod's own unit calls on a host of instances. On one that also
    // routes calls, a call onto another carrier goes through the host too.
    let carriers = be.mods.call.is_some() && keeping.by_handle();
    let place = RunPlace {
        ctx: be.mods.call.is_some().then(|| m.global(0)),
        handle: (carriers || (signalled && keeping.by_handle()))
            .then(|| [m.global(0), m.global(0)]),
    };
    let abi = calls::CallAbi {
        mod_id: input.mod_id,
        prelude: input.prelude,
        units,
        foreign: input.foreign,
        own: match (place.ctx, keeping.by_handle()) {
            (Some(g), false) => calls::OwnOffers::Direct(g),
            _ => calls::OwnOffers::Remote,
        },
        by_handle: keeping.by_handle(),
        answers: signals.is_some(),
        carriers,
        near: be.mods.near.is_some(),
        structs: be.mods.call_struct.is_some(),
    };
    let mut table = match be.mods.call {
        Some(_) => {
            let table = abi.table(&m);
            let fs = abi.functions(&mut m, input.wide_things)?;
            m.functions.extend(fs);
            table
        }
        None => calls::CallTable::default(),
    };
    if be.mods.raise.is_some() {
        let lines = events::event_table_lines(input.prelude, units, &between);
        (table.raises, table.hears_own, table.hears) = (lines.raises, lines.own, lines.hears);
    }
    // The end of each task that answers another mod's call, and its answer sent.
    let waiting = calls::waiting_fns(
        &m,
        input.mod_id,
        units,
        signals.is_some(),
        keeping.by_handle(),
    );
    m.functions.extend(waiting);
    // Sent by the end of a task that answers, and by a run whose unit raises an
    // event waited for on another carrier.
    let sends = scan::module_calls(&m, calls::SIGNAL) || sends_events;
    if let (Some(s), true) = (signals, sends) {
        m.functions.push(paused::signal_fn(s));
        m.imports.push(s.send.import());
    }
    // What code that reaches another carrier's units calls.
    let reach = remote::Reach {
        keeping: &keeping,
        units,
        paused: paused.as_ref(),
        frames: FRAMES,
        through_host: carriers,
        names: &names,
    };
    let reached = remote::functions(&mut m, &reach)?;
    m.functions.extend(reached);
    // What code finds of carriers.
    let found = find::found(&m);
    let (finds, imports) = find::functions(&mut m, &found, &be.find, &names)?;
    m.functions.extend(finds);
    m.imports.extend(imports);
    let run = Around {
        be,
        keeping: &keeping,
        events: &events,
        units,
        paused: paused.as_ref(),
        place,
        releases: &releases,
    };
    let run_export = run_fn(&mut m, &run, &entries);
    m.functions.push(run_export);
    if let Some((_, serve)) = &be.mods.call {
        let f = serve_fn(&mut m, &run);
        m.functions.push(f);
        m.exports.push(patina_ir::Export {
            name: serve.clone(),
            func: SERVE_EXPORT.into(),
        });
    }
    if let Some((_, hear)) = &be.mods.raise {
        let f = hear_fn(&mut m, &run);
        m.functions.push(f);
        m.exports.push(patina_ir::Export {
            name: hear.clone(),
            func: HEAR_EXPORT.into(),
        });
    }
    if let Some(s) = signals {
        let f = deliver_fn(&mut m, &run);
        m.functions.push(f);
        m.exports.push(patina_ir::Export {
            name: s.deliver.clone(),
            func: DELIVER_EXPORT.into(),
        });
    }
    if let (Some(export), Some(at)) = (
        be.instances.as_ref().and_then(|i| i.upgrade.as_ref()),
        copy_at,
    ) {
        let f = upgrade_fn(&mut m, &run, at);
        m.functions.push(f);
        m.exports.push(patina_ir::Export {
            name: export.clone(),
            func: UPGRADE_EXPORT.into(),
        });
    }
    if let Some(t) = &be.tasks {
        let resume = resume_fn(&mut m, &run);
        m.functions.push(resume);
        m.exports.push(patina_ir::Export {
            name: t.resume.clone(),
            func: RESUME.into(),
        });
    }
    if let Some(fire) = &be.fire {
        let f = fire_fn(&mut m, &run);
        m.functions.push(f);
        m.exports.push(patina_ir::Export {
            name: fire.clone(),
            func: FIRE.into(),
        });
    }
    if let (Some((save, load)), Some(k)) = (&be.snapshot, keeping.kept()) {
        m.functions.extend(keep::snapshot_fns(k));
        let loads = match run.paused {
            Some(_) => {
                let told = load_told_fn(&mut m, &run);
                m.functions.push(told);
                LOAD_TOLD
            }
            None => keep::LOAD_STATE,
        };
        m.exports.push(patina_ir::Export {
            name: save.clone(),
            func: keep::SAVE_STATE.into(),
        });
        m.exports.push(patina_ir::Export {
            name: load.clone(),
            func: loads.into(),
        });
    }
    super::traits::trait_fns(&mut m, input.prelude)?;
    // A var that holds an entity keeps the host's handle as it is.
    let kept = remote::kept_carrier_fns(&m);
    m.functions.extend(kept);
    let placed = place.functions(&m, sends_events, gone);
    m.functions.extend(placed);
    let (glue, imports) = calls::glue_fns(&m, &be.mods);
    m.functions.extend(glue);
    m.imports.extend(imports);

    // Each op on a conserved value a call of the ledger's, and each nested run a
    // transaction inside the run's.
    if let Some(lg) = &be.ledger {
        ledger::lower(&mut m, lg);
        m.imports.extend(lg.imports());
    }
    if let Some(tx) = &be.transactions {
        transactions::lower(&mut m, tx);
        m.imports.extend(tx.imports());
    }
    let faults = super::faults::Faults::of(&mut m, be.fault.as_ref());
    let mut used = Used::default();
    for i in 0..m.functions.len() {
        let body = std::mem::take(&mut m.functions[i].body);
        m.functions[i].body = rewrite::rewrite(body, |inst, out| {
            host_inst(be, &events, &faults, paused.as_ref(), inst, out, &mut used)
        })?;
    }
    for id in &used.bindings {
        let glue = abi::glue(&mut m, &be.plans[id]);
        m.functions.push(glue);
    }
    if let (true, Some(draw)) = (used.random, &be.random) {
        m.imports.push(draw.import());
    }
    m.exports.push(patina_ir::Export {
        name: be.entry.clone(),
        func: RUN.into(),
    });
    m.exports.push(patina_ir::Export {
        name: runtime::REALLOC.into(),
        func: runtime::REALLOC.into(),
    });

    // Last, once every function is made: what a fault calls, and the site register
    // each statement that can fail the run sets.
    faults.finish(&mut m);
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
    let component = match be.mods.call.is_some() || be.mods.raise.is_some() {
        true => patina_wasm::sections::with_custom_section(
            component,
            calls::SECTION,
            table.write().as_bytes(),
        ),
        false => component,
    };
    Ok(Linked {
        component,
        core: core.bytes,
        data_files: Vec::new(),
        pir: m,
        replicated_parts: Vec::new(),
        host: Box::new(super::GenericLinked {
            units: units.to_vec(),
            shapes: units
                .iter()
                .map(|u| crate::carry::UnitShape::of(u, input.prelude))
                .collect(),
            waits: crate::carry::WaitShape::of(lowered.iter().copied()),
            calls: table,
            versions: releases.versions().to_vec(),
            saved_enums: (input.prelude.enums.iter())
                .filter(|e| e.name.ends_with(patina_sema::prelude::AS_SAVED))
                .cloned()
                .collect(),
        }),
    })
}

/// What the rewrite of host instructions used: the host functions whose glue the
/// module calls, and whether it draws.
#[derive(Default)]
struct Used {
    bindings: BTreeSet<BindingId>,
    random: bool,
}

/// A host instruction that holds no others, rewritten onto `out`: a host call into
/// a call of its glue, a draw into a call of the host's `guest.random`, a fault into
/// a trap, said first through the host's `guest.fault` when it names one.
fn host_inst(
    be: &GenericBackend,
    events: &Events,
    faults: &super::faults::Faults,
    paused: Option<&Paused>,
    i: Inst,
    out: &mut Vec<Inst>,
    used: &mut Used,
) -> Result<(), String> {
    let cancel = be.tasks.as_ref().and_then(|t| t.cancel);
    match i {
        // `task.cancel()`: the backend's own. A mod with no code that waits has
        // started no task to cancel.
        Inst::HostCall { binding, args, .. } if Some(binding) == cancel => {
            if paused.is_some() {
                out.push(Inst::Call {
                    callee: Callee::Func(paused::CANCEL.into()),
                    args,
                    results: vec![],
                });
            }
        }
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
            used.bindings.insert(binding);
            out.push(Inst::Call {
                callee: Callee::Func(plan.glue.clone()),
                args,
                results,
            });
        }
        Inst::Fault {
            site, reason, text, ..
        } => faults.rewrite(site, &reason, text, out),
        // Heard after the run, by the handlers that hear it.
        Inst::Emit {
            unit, event, args, ..
        } => out.push(events.emit(&unit, &event, args)),
        // A nested run: what it raised, and the tasks it started, are dropped when
        // it fails.
        i @ (Inst::RunBegin | Inst::RunEnd { .. }) => {
            if let Some(p) = paused {
                p.nested(&i, out);
            }
            events.nested(i, out);
        }
        // `random(in:)`: the host's draw, given the call's site, the run's subject
        // and the range ([`patina_ir::host_ops::RANDOM`]'s values are the range's
        // ends, then the subject).
        Inst::HostOp { op, args, results }
            if op.name == patina_ir::host_ops::RANDOM && be.random.is_some() =>
        {
            let draw = be.random.as_ref().expect("checked by the arm's guard");
            let site = op.int(0).unwrap_or_default() as i64;
            used.random = true;
            out.push(Inst::Call {
                callee: Callee::Import {
                    module: draw.module.clone(),
                    name: draw.name.clone(),
                },
                args: vec![
                    Operand::I64(site),
                    args[2].clone(),
                    args[0].clone(),
                    args[1].clone(),
                ],
                results,
            });
        }
        Inst::HostOp { op, .. } => {
            return Err(format!(
                "the generic backend has no host op `{}`: the host would answer it",
                op.name
            ));
        }
        Inst::Conserved { .. } => {
            return Err(
                "the generic backend keeps conserved values only in a host's ledger (`guest.ledger`)"
                    .into(),
            );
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

/// Where the run in progress is kept, in globals a run's start sets: its frame
/// table, on a host that routes calls (for a call through a trait onto the mod's own
/// unit, [`calls::OwnOffers::Direct`], and a call onto its own carrier); and its
/// handle, in two halves, on a host of instances whose calls onto another carrier go
/// through the host or whose waits on another carrier's event are signals. Each is
/// read through a function ([`patina_ir::RUN_CTX`], [`patina_ir::RUN_HANDLE`]). A
/// call the host serves runs on another instance, so a run's globals are its own.
#[derive(Clone, Copy)]
struct RunPlace {
    ctx: Option<patina_ir::GlobalId>,
    handle: Option<[patina_ir::GlobalId; 2]>,
}

impl RunPlace {
    /// At a run's start: its frame table `ctx` and `handle` kept.
    fn set(&self, b: &mut FnBuilder, ctx: Local, handle: &Operand) {
        if let Some(g) = self.ctx {
            b.emit(Inst::SetGlobal(g, l(ctx)));
        }
        if let Some([lo, hi]) = self.handle {
            let h = b.set(ValTy::I64, patina_ir::Expr::Op(handle.clone()));
            let low = b.un(patina_ir::UnOp::Wrap, ValTy::I64, l(h));
            let high = b.bin64(patina_ir::BinOp::ShrU, l(h), i64c(32));
            let high = b.un(patina_ir::UnOp::Wrap, ValTy::I64, l(high));
            b.emit(Inst::SetGlobal(lo, l(low)));
            b.emit(Inst::SetGlobal(hi, l(high)));
        }
    }

    /// [`patina_ir::RUN_CTX`] and [`patina_ir::RUN_HANDLE`], each when `m`'s code
    /// calls it; and the carrier key and the gone-carrier check a wait on another
    /// carrier's event calls (`carrier_events`, [`paused`]'s `waits`).
    fn functions(&self, m: &Module, carrier_events: bool, gone: bool) -> Vec<Function> {
        let mut out = Vec::new();
        if let (Some(g), true) = (self.ctx, scan::module_calls(m, patina_ir::RUN_CTX)) {
            let mut b = FnBuilder::new(patina_ir::RUN_CTX, vec![], vec![ValTy::I32]);
            b.ret(vec![Operand::Global(g)]);
            out.push(b.finish());
        }
        if let (Some([lo, hi]), true) = (self.handle, scan::module_calls(m, patina_ir::RUN_HANDLE))
        {
            let mut b = FnBuilder::new(patina_ir::RUN_HANDLE, vec![], vec![ValTy::I64]);
            let low = b.un(patina_ir::UnOp::ExtendU, ValTy::I32, Operand::Global(lo));
            let high = b.un(patina_ir::UnOp::ExtendU, ValTy::I32, Operand::Global(hi));
            let high = b.bin64(patina_ir::BinOp::Shl, l(high), i64c(32));
            let h = b.bin64(patina_ir::BinOp::Or, l(high), l(low));
            b.ret(vec![l(h)]);
            out.push(b.finish());
        }
        if carrier_events {
            out.push(paused::carrier_key_fn());
            if scan::module_calls(m, task_rt::GONE_ON) {
                out.push(paused::gone_on_fn(gone));
            }
        }
        out
    }
}

/// What a run and a resume share: the backend, where state is kept, the event
/// queue, the units, and the mod's paused calls.
struct Around<'a> {
    be: &'a GenericBackend,
    keeping: &'a Keeping<'a>,
    events: &'a Events,
    units: &'a [UnitSig],
    paused: Option<&'a Paused<'a>>,
    /// Where the run in progress is kept, for a call onto the mod's own unit.
    place: RunPlace,
    /// The version each unit's persisted vars are kept at.
    releases: &'a Releases,
}

impl Around<'_> {
    /// `body` between a run's start and its end. The run's frames are made and each
    /// unit's state put in ([`Keeping::begin`]), with its paused calls; after
    /// `body`, the events it raised are told to the host ([`Events::tell_all`]), the
    /// persisted vars are saved, the host is told the handle's next wake when it
    /// changed, each unit's state is kept ([`Keeping::end`]) and the heap is reset.
    fn around(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        handle: &Operand,
        body: impl FnOnce(&mut FnBuilder, &mut Module, Local),
    ) {
        self.around_telling(b, m, handle, false, body);
    }

    /// [`Around::around`], telling the host the handle's next wake even when it
    /// didn't change (`always`): after a load, the host knows nothing of it.
    fn around_telling(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        handle: &Operand,
        always: bool,
        body: impl FnOnce(&mut FnBuilder, &mut Module, Local),
    ) {
        self.around_kept_if(b, m, handle, always, None, |b, m, ctx, _| body(b, m, ctx));
    }

    /// [`Around::around_telling`], what the run did kept only when `kept` (a local
    /// `body` sets) is true: else what it raised isn't told, its persisted vars
    /// aren't saved and its units' state isn't kept, so the run changed nothing. A
    /// served call that failed is undone so.
    ///
    /// On a host of transactions the run is one ([`transactions`]): begun first,
    /// and ended after what it raised was told, before anything is kept, so a
    /// run the host refuses (its ledger still holds a value) traps and keeps nothing.
    fn around_kept_if(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        handle: &Operand,
        always: bool,
        kept: Option<Local>,
        body: impl FnOnce(&mut FnBuilder, &mut Module, Local, Option<&BTreeMap<usize, Local>>),
    ) {
        self.events.clear(b);
        if self.paused.is_some() {
            b.call_fn(paused::CLEAR, vec![], &[]);
        }
        let tx = self.be.transactions.as_ref();
        if let Some(tx) = tx {
            tx.begin(b);
        }
        let ctx = b.call_fn(FRAMES, vec![], &[ValTy::I32])[0];
        self.place.set(b, ctx, handle);
        let scope = keep::Scope {
            ctx,
            handle,
            units: self.units,
            paused: self.paused,
            tasks: Tasks::Own,
        };
        let started = self.keeping.begin(b, m, &scope);
        let before = self.paused.map(|p| p.before(b, always));
        let carried = started.carried();
        body(b, m, ctx, carried.as_ref());
        let keep = |b: &mut FnBuilder, m: &mut Module| {
            self.events.tell_all(b, handle);
            if let Some(tx) = tx {
                tx.end(b, m, i32c(1));
            }
            let persist = self.be.guest.persist.as_ref();
            if persist.is_some() {
                super::persist::save_vars(b, m, ctx, self.units);
            }
            releases::save_versions(b, m, self.units, self.releases, persist);
            if let (Some(p), Some(before)) = (self.paused, before) {
                p.tell(b, before, handle);
            }
            self.keeping.end(b, m, &scope, &started);
        };
        match (kept, tx) {
            (None, _) => keep(b, m),
            (Some(k), None) => b.if_(l(k), |b| keep(b, m)),
            (Some(k), Some(tx)) => b.if_else(l(k), |b| keep(b, m), |b| tx.undo(b)),
        }
        b.call_fn(runtime::RESET, vec![], &[]);
    }
}

/// The entry export's function: `run(entry: string) -> s64` as the canonical ABI
/// passes it (the name's bytes and their count), and the handle after them on a
/// host of instances. Between a run's start and end ([`Around::around`]) it runs
/// the body of that name about the handle (0 on a host of singletons). It gives
/// back the body's `int`, or 0. A name that is no body's traps.
fn run_fn(m: &mut Module, run: &Around<'_>, entries: &[Entry]) -> Function {
    let mut params = vec![ValTy::I32, ValTy::I32];
    if run.keeping.by_handle() {
        params.push(ValTy::I64);
    }
    let mut b = FnBuilder::new(RUN, params, vec![ValTy::I64]);
    let (p, n) = (b.param(0), b.param(1));
    let handle = match run.keeping.by_handle() {
        true => l(b.param(2)),
        false => i64c(0),
    };
    let answer = b.local(ValTy::I64);
    let by_name: BTreeMap<&str, &Entry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();
    run.around(&mut b, m, &handle, |b, m, ctx| {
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
    });
    b.ret(vec![l(answer)]);
    b.finish()
}

/// The resume export's function (`guest.tasks.resume`): `resume(now: s64)`, or
/// `resume(handle: u64, now: s64)` on a host of instances. Between a run's start and
/// end ([`Around::around`]) it resumes every paused call of the handle due at `now`
/// ([`paused`]). A mod with no code that waits has none, and does nothing.
fn resume_fn(m: &mut Module, run: &Around<'_>) -> Function {
    let by_handle = run.keeping.by_handle();
    let params = match by_handle {
        true => vec![ValTy::I64, ValTy::I64],
        false => vec![ValTy::I64],
    };
    let mut b = FnBuilder::new(RESUME, params, vec![]);
    let (handle, now) = match by_handle {
        true => (l(b.param(0)), b.param(1)),
        false => (i64c(0), b.param(0)),
    };
    if run.paused.is_some() {
        run.around(&mut b, m, &handle, |b, _, ctx| {
            b.call_fn(paused::PASS, vec![l(ctx), handle.clone(), l(now)], &[]);
        });
    }
    b.ret(vec![]);
    b.finish()
}

/// The upgrade export's function (`guest.instances.upgrade`): `upgrade(handle:
/// u64)`, which a host that releases a new build calls for each carrier. Between a
/// run's start and end ([`Around::around`]) each copy on the handle that an older
/// version kept runs its unit's `upgrade(old)` ([`releases::upgrade_copies`]); the
/// run's end keeps every copy, its bytes recording this build's version. An upgrade
/// that faults traps, and the host undoes the run.
fn upgrade_fn(m: &mut Module, run: &Around<'_>, at: releases::CopyAt) -> Function {
    let mut b = FnBuilder::new(UPGRADE_EXPORT, vec![ValTy::I64], vec![]);
    let handle = l(b.param(0));
    run.around(&mut b, m, &handle, |b, _, ctx| {
        releases::upgrade_copies(b, (ctx, &handle), run.units, run.releases, at);
    });
    b.ret(vec![]);
    b.finish()
}

/// The fire export's function (`guest.fire`): `fire(event: string, payload:
/// list<u8>)`, or `fire(event: string, handle: u64, payload: list<u8>)` on a host of
/// instances, as the canonical ABI passes them. Between a run's start and end
/// ([`Around::around`]) the host's event of that name is queued with the values the
/// payload holds ([`Events::fire`]) and told to the host for its handlers, and the paused calls that
/// wait for it wake at the next resume.
fn fire_fn(m: &mut Module, run: &Around<'_>) -> Function {
    let by_handle = run.keeping.by_handle();
    let mut params = vec![ValTy::I32, ValTy::I32];
    if by_handle {
        params.push(ValTy::I64);
    }
    params.extend([ValTy::I32, ValTy::I32]);
    let mut b = FnBuilder::new(FIRE, params, vec![]);
    let name = [b.param(0), b.param(1)];
    let (handle, payload) = match by_handle {
        true => (l(b.param(2)), b.param(3)),
        false => (i64c(0), b.param(2)),
    };
    run.around(&mut b, m, &handle, |b, m, _| {
        run.events.fire(b, m, name, payload);
    });
    b.ret(vec![]);
    b.finish()
}

/// The hear export's function (`guest.mods.hear`): `hear(event: u64, handle: u64,
/// payload: list<u8>)`, an event the host hands to one of the mod's handlers, as the
/// canonical ABI passes it. Between a run's start and end ([`Around::around`]) the
/// handler of that id ([`calls::handler_id`]) runs with the values the payload holds
/// ([`Events::hear`]). On a host of singletons the run is about handle 0, whatever
/// the host passes.
fn hear_fn(m: &mut Module, run: &Around<'_>) -> Function {
    let params = vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32];
    let mut b = FnBuilder::new(HEAR_EXPORT, params, vec![]);
    let (handler, payload) = (b.param(0), b.param(2));
    let handle = match run.keeping.by_handle() {
        true => l(b.param(1)),
        false => i64c(0),
    };
    run.around_kept_if(&mut b, m, &handle, false, None, |b, _, ctx, carried| {
        (run.events).hear(b, (l(ctx), &handle), (handler, payload), carried);
    });
    b.ret(vec![]);
    b.finish()
}

/// The deliver export's function (`guest.tasks.signals.deliver`): `deliver([handle:
/// u64,] key: u64, payload: list<u8>)`, an answer another run sent on a key this
/// handle's paused calls listen for, as the canonical ABI passes it. Between a run's
/// start and end it wakes each task that waits for the key
/// ([`paused::deliver_answer`]): due at the next resume. A mod whose code waits for
/// no answer listens for none, so its deliver does nothing.
fn deliver_fn(m: &mut Module, run: &Around<'_>) -> Function {
    let by_handle = run.keeping.by_handle();
    let mut params = vec![ValTy::I64, ValTy::I32, ValTy::I32];
    if by_handle {
        params.insert(0, ValTy::I64);
    }
    let mut b = FnBuilder::new(DELIVER_EXPORT, params, vec![]);
    let at = usize::from(by_handle);
    let (key, bytes, len) = (b.param(at), b.param(at + 1), b.param(at + 2));
    let handle = match by_handle {
        true => l(b.param(0)),
        false => i64c(0),
    };
    if run.paused.is_some_and(Paused::listens) {
        run.around(&mut b, m, &handle, |b, _, _| {
            paused::deliver_answer(b, key, bytes, len);
        });
    }
    b.ret(vec![]);
    b.finish()
}

/// The serve export's function (`guest.mods.serve`): `serve(unit: u64, function:
/// u64, handle: u64, args: list<u8>) -> result<list<u8>, list<u8>>` as the canonical
/// ABI passes it, its answer in a return area (the case, 0 for `ok`, then the list).
/// Between a run's start and end the function another mod called runs
/// ([`calls::SERVE`]); when it failed, the run keeps nothing
/// ([`Around::around_kept_if`]). The return area and the answer's bytes are made
/// before the run's end resets the heap, which leaves them as they are.
fn serve_fn(m: &mut Module, run: &Around<'_>) -> Function {
    let params = vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32];
    let mut b = FnBuilder::new(SERVE_EXPORT, params, vec![ValTy::I32]);
    let (unit, function, handle, args, len) =
        (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
    let ok = b.local(ValTy::I32);
    let area = b.local(ValTy::I32);
    run.around_kept_if(&mut b, m, &l(handle), false, Some(ok), |b, _, ctx, _| {
        let a = b.call_fn(runtime::ALLOC, vec![i32c(12), i32c(4)], &[ValTy::I32])[0];
        b.assign(area, patina_ir::Expr::Op(l(a)));
        let args = vec![l(ctx), l(unit), l(function), l(handle), l(args), l(len)];
        let r = b.call_fn(calls::SERVE, args, &[ValTy::I32; 3]);
        b.assign(ok, patina_ir::Expr::Op(l(r[0])));
        let case = b.bin32(patina_ir::BinOp::Eq, l(r[0]), i32c(0));
        b.store(MemTy::U8, l(area), 0, l(case));
        b.store(MemTy::I32, l(area), 4, l(r[1]));
        b.store(MemTy::I32, l(area), 8, l(r[2]));
    });
    b.ret(vec![l(area)]);
    b.finish()
}

/// [`LOAD_TOLD`]: `load-state(state: list<u8>)` ([`keep::LOAD_STATE`]), then a run
/// with no body, which reads the loaded state in and tells the host its next wake
/// (`-1` when nothing waits), so a host that loads a save needn't guess when to
/// resume.
fn load_told_fn(m: &mut Module, run: &Around<'_>) -> Function {
    let mut b = FnBuilder::new(LOAD_TOLD, vec![ValTy::I32, ValTy::I32], vec![]);
    let (bytes, len) = (b.param(0), b.param(1));
    b.call_fn(keep::LOAD_STATE, vec![l(bytes), l(len)], &[]);
    run.around_telling(&mut b, m, &i64c(0), true, |_, _, _| {});
    b.ret(vec![]);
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
    // A wait the host can't wake is the reason to give, before what it calls.
    if let Some(reason) = missing.iter().find_map(|name| waits_for(name)) {
        return Err(format!(
            "the mod's code {reason}, and a generic host has no way to wake it: a time, a \
             condition, a call of the mod's own, and an event of its own carrier's or its \
             host's wake a paused call"
        ));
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

/// What code that calls the task runtime's entry `name` waits for, when it is a wake
/// a generic host doesn't give: another carrier's event (or one this backend has no
/// decoder for), a change, another mod's call, or a narrowed handle kept across a
/// wait.
fn waits_for(name: &str) -> Option<&'static str> {
    Some(match name {
        task_rt::GONE_ON => "waits for another carrier's event",
        task_rt::ON_EVENT | task_rt::TAKE_EVENT | task_rt::EVENTS_CLEAR => "waits for an event",
        task_rt::WATCH => "waits for a change",
        task_rt::ON_SIGNAL | task_rt::TAKE_SIGNAL => "waits for another mod's call",
        task_rt::NARROWED_AGAIN => "keeps a narrowed handle across a wait",
        n if n.starts_with(task_rt::EVENT_TAKE) => "waits for an event",
        _ => return None,
    })
}
