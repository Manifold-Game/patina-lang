//! Loading a generic host's paused calls and snapshot (`guest.tasks`,
//! `guest.snapshot`): each export and import checked to be what its role needs.

use patina_host::description::{GuestSignals, GuestSnapshot, GuestTasks};
use patina_sema::{HostPrelude, Ty};
use wit_parser::{Function, Resolve, Type, TypeDefKind, WorldId, WorldItem, WorldKey};

use super::paused::{SignalCalls, TaskCalls};
use crate::abi::shape::{def, unalias};

/// `guest.tasks`, checked: the world exports `resume`, the host's `wake` is what a
/// wake needs, and the member that cancels a task is one.
pub(super) fn task_calls(
    resolve: &Resolve,
    world: WorldId,
    prelude: &HostPrelude,
    t: &GuestTasks,
    version: &str,
    by_handle: bool,
) -> Result<TaskCalls, String> {
    let (handle, with) = match by_handle {
        true => ("handle: u64, ", "a host that keeps instances"),
        false => ("", "a host of singletons"),
    };
    let resume = export(resolve, world, &t.resume)?;
    if !takes(resolve, resume, by_handle) || resume.result.is_some() {
        return Err(format!(
            "host.json: `guest.tasks.resume` names `{}`, which on {with} must be \
             `func({handle}now: s64)`",
            t.resume
        ));
    }
    let (iface, func) = super::load::function_of(&t.wake, version)?;
    let wake = patina_wasm::abi::function(resolve, &iface, &func)?;
    if !takes(resolve, wake, by_handle) || wake.result.is_some() {
        return Err(format!(
            "host.json: `guest.tasks.wake` names `{}`, which on {with} must be \
             `func({handle}at: s64)`",
            t.wake
        ));
    }
    let cancel = match t.cancel.as_deref() {
        None => None,
        Some(target) => {
            let m = prelude
                .all_members()
                .find(|m| m.target.as_deref() == Some(target))
                .ok_or_else(|| {
                    format!(
                        "host.json: `guest.tasks.cancel` names `{target}`, which the prelude doesn't declare"
                    )
                })?;
            if m.receiver != Ty::Task || !m.params.is_empty() || m.result != Ty::Unit {
                return Err(format!(
                    "host.json: `guest.tasks.cancel` names `{target}`, which must be \
                     `host fn Task.cancel()`: a task's, given nothing, giving nothing"
                ));
            }
            Some(m.id)
        }
    };
    let signals = t
        .signals
        .as_ref()
        .map(|s| signal_calls(resolve, world, s, version, by_handle))
        .transpose()?;
    Ok(TaskCalls {
        resume: t.resume.clone(),
        wake: patina_wasm::abi::import_sig(resolve, &iface, &func)?,
        rate: t.rate,
        cancel,
        signals,
    })
}

/// `guest.tasks.signals`, checked: `send` and `listen` are the host's functions of
/// their shapes, and the world exports `deliver` ([`SignalCalls`]).
fn signal_calls(
    resolve: &Resolve,
    world: WorldId,
    s: &GuestSignals,
    version: &str,
    by_handle: bool,
) -> Result<SignalCalls, String> {
    let handle = if by_handle { "u64, " } else { "" };
    let send = super::members::import(
        resolve,
        "tasks.signals.send",
        &s.send,
        "func(u64, list<u8>)",
        version,
    )?;
    let listen = super::members::import(
        resolve,
        "tasks.signals.listen",
        &s.listen,
        &format!("func({handle}list<u64>)"),
        version,
    )?;
    super::members::export(
        resolve,
        world,
        "tasks.signals.deliver",
        &s.deliver,
        &format!("func({handle}u64, list<u8>)"),
    )?;
    Ok(SignalCalls {
        send,
        listen,
        deliver: s.deliver.clone(),
    })
}

/// `guest.snapshot`, checked: the world exports `save: func() -> list<u8>` and
/// `load: func(state: list<u8>)`.
pub(super) fn check_snapshot(
    resolve: &Resolve,
    world: WorldId,
    s: &GuestSnapshot,
) -> Result<(), String> {
    let bytes = |t: &Type| matches!(def(resolve, t), Some(TypeDefKind::List(e)) if unalias(resolve, e) == Type::U8);
    let save = export(resolve, world, &s.save)?;
    if !save.params.is_empty() || !save.result.as_ref().is_some_and(bytes) {
        return Err(format!(
            "host.json: `guest.snapshot.save` names `{}`, which must be `func() -> list<u8>`",
            s.save
        ));
    }
    let load = export(resolve, world, &s.load)?;
    if load.params.len() != 1 || !bytes(&load.params[0].ty) || load.result.is_some() {
        return Err(format!(
            "host.json: `guest.snapshot.load` names `{}`, which must be `func(state: list<u8>)`",
            s.load
        ));
    }
    Ok(())
}

/// `guest.fire`, checked: the world exports it as `func(event: string, payload:
/// list<u8>)` (with `handle: u64` after the event on a host that keeps instances),
/// and every event of `surface.events` carries only values a payload writes. A
/// profile that declares events names it.
pub(super) fn check_fire(
    resolve: &Resolve,
    world: WorldId,
    guest: &patina_host::description::Guest,
    prelude: &HostPrelude,
    by_handle: bool,
) -> Result<Option<String>, String> {
    let events = &prelude.surface.events;
    let Some(name) = &guest.fire else {
        return match events.keys().next() {
            None => Ok(None),
            Some(e) => Err(format!(
                "host.json: `surface.events` declares `{e}`, and no `guest.fire` names the \
                 export the host fires it through"
            )),
        };
    };
    let bytes = |t: &Type| matches!(def(resolve, t), Some(TypeDefKind::List(e)) if unalias(resolve, e) == Type::U8);
    let f = export(resolve, world, name)?;
    let want = 2 + usize::from(by_handle);
    let shaped = f.params.len() == want
        && unalias(resolve, &f.params[0].ty) == Type::String
        && (!by_handle || unalias(resolve, &f.params[1].ty) == Type::U64)
        && bytes(&f.params[want - 1].ty)
        && f.result.is_none();
    if !shaped {
        let handle = if by_handle { "handle: u64, " } else { "" };
        return Err(format!(
            "host.json: `guest.fire` names `{name}`, which must be \
             `func(event: string, {handle}payload: list<u8>)`"
        ));
    }
    if let (Some(e), None) = (
        events.keys().next(),
        guest.mods.as_ref().and_then(|m| m.raise.as_ref()),
    ) {
        return Err(format!(
            "host.json: `surface.events` declares `{e}`, and `guest.mods` names no `raise` and \
             `hear`: a fired event's handlers each run through them"
        ));
    }
    for event in events.keys() {
        let Some(e) = prelude.event(event) else {
            continue;
        };
        if let Some(p) = e.params.iter().find(|p| !super::payload::carries(p.ty)) {
            return Err(format!(
                "host.json: the event `{event}`'s value `{}` is a `{}`: a fired event \
                 carries whole numbers, floats and quantities, bools, strings and enums \
                 without values",
                p.name, p.ty
            ));
        }
    }
    Ok(Some(name.clone()))
}

/// The world's exported function `name`.
pub(super) fn export<'r>(
    resolve: &'r Resolve,
    world: WorldId,
    name: &str,
) -> Result<&'r Function, String> {
    let w = &resolve.worlds[world];
    w.exports
        .iter()
        .find_map(|(k, export)| match (k, export) {
            (WorldKey::Name(n), WorldItem::Function(f)) if n == name => Some(f),
            _ => None,
        })
        .ok_or_else(|| format!("world `{}` exports no function `{name}`", w.name))
}

/// Whether `f` takes `(handle: u64, _: s64)` on a host of instances, or `(_: s64)`
/// on one of singletons.
fn takes(resolve: &Resolve, f: &Function, by_handle: bool) -> bool {
    let want: &[Type] = match by_handle {
        true => &[Type::U64, Type::S64],
        false => &[Type::S64],
    };
    f.params.len() == want.len()
        && f.params
            .iter()
            .zip(want)
            .all(|(p, w)| unalias(resolve, &p.ty) == *w)
}
