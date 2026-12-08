//! A mod's state taken and put back on this tier: by its `save-state` and
//! `load-state`, as a reload takes and puts it, for a reload and for an undone
//! transaction's mods ([`crate::run::entered`]).

use wasmi::AsContextMut;

use super::Host;
use crate::run::entered::Undo;

/// Mod `m`'s `save-state`: the bytes its return area points at.
pub(super) fn save(mut ctx: impl AsContextMut<Data = Host>, m: usize) -> Result<Vec<u8>, String> {
    let e = ctx.as_context_mut().data().mods[m].clone();
    let area = e
        .save_state
        .call(&mut ctx, ())
        .map_err(|e| format!("`save-state`: {e}"))?;
    let mut words = [0u8; 8];
    e.memory
        .read(&ctx, area as u32 as usize, &mut words)
        .map_err(|e| format!("`save-state`'s return area: {e}"))?;
    let [p, n] = [0, 4]
        .map(|at| u32::from_le_bytes([words[at], words[at + 1], words[at + 2], words[at + 3]]));
    let mut bytes = vec![0; n as usize];
    e.memory
        .read(&ctx, p as usize, &mut bytes)
        .map_err(|e| format!("`save-state`'s bytes: {e}"))?;
    Ok(bytes)
}

/// `bytes` in mod `m`'s memory, as the canonical ABI passes a string or a list:
/// where they are, and how many.
pub(super) fn put(
    mut ctx: impl AsContextMut<Data = Host>,
    m: usize,
    bytes: &[u8],
) -> Result<(i32, i32), String> {
    let e = ctx.as_context_mut().data().mods[m].clone();
    let n = bytes.len() as i32;
    let p = e
        .realloc
        .call(&mut ctx, (0, 0, 1, n.max(1)))
        .map_err(|e| format!("`cabi_realloc`: {e}"))?;
    e.memory
        .write(&mut ctx, p as u32 as usize, bytes)
        .map_err(|e| format!("bytes into the module's memory: {e}"))?;
    Ok((p, n))
}

/// Mod `m`'s `load-state` given `state`: the mod as it was when it was saved.
pub(super) fn load(
    mut ctx: impl AsContextMut<Data = Host>,
    m: usize,
    state: &[u8],
) -> Result<(), String> {
    let (p, n) = put(&mut ctx, m, state)?;
    let e = ctx.as_context_mut().data().mods[m].clone();
    e.load_state
        .call(&mut ctx, (p, n))
        .map_err(|e| format!("`load-state`: {e}"))
}

/// Mod `m` kept as it is in the innermost transaction, before a call enters it,
/// unless that transaction keeps it already.
pub(super) fn keep_entered(
    mut ctx: impl AsContextMut<Data = Host>,
    m: usize,
) -> Result<(), String> {
    if !ctx.as_context_mut().data().entered.entering(m) {
        return Ok(());
    }
    let state = save(&mut ctx, m)?;
    let mut c = ctx.as_context_mut();
    let h = c.data_mut();
    h.entered.enter(m, state, &h.store);
    Ok(())
}

/// What an undone transaction puts back: the outbox cut back, the store, then
/// each mod it entered (whose `load-state` tells the toy its wake and what it
/// listens for again).
pub(super) fn put_back(
    mut ctx: impl AsContextMut<Data = Host>,
    undo: Undo<Vec<u8>>,
) -> Result<(), String> {
    let mut c = ctx.as_context_mut();
    let h = c.data_mut();
    h.outbox.truncate(undo.sent);
    if let Some(store) = undo.store {
        h.store = store;
    }
    for (m, state) in &undo.mods {
        load(&mut ctx, *m, state)?;
    }
    Ok(())
}
