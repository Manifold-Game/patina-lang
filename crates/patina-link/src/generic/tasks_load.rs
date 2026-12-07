//! Loading a generic host's paused calls and snapshot (`guest.tasks`,
//! `guest.snapshot`): each export and import checked to be what its role needs.

use patina_host::description::{GuestSnapshot, GuestTasks};
use patina_sema::{HostPrelude, Ty};
use wit_parser::{Function, Resolve, Type, TypeDefKind, WorldId, WorldItem, WorldKey};

use super::paused::TaskCalls;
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
    Ok(TaskCalls {
        resume: t.resume.clone(),
        wake: patina_wasm::abi::import_sig(resolve, &iface, &func)?,
        rate: t.rate,
        cancel,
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
