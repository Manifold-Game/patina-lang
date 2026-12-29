//! A release on carriers: a mod's worlds take up its next version, as a host of
//! instances releases a new build over the copies it keeps.
//!
//! Each of the mod's worlds gets the next version's code, its vars carried by name
//! and its paused calls taken over, as the built tiers' decoders read the copies the
//! host kept. Then each carrier's copies that an older version kept run their
//! `upgrade(old)`, carrier by carrier in the nodes' order, each a run of its own:
//! what the built tiers' `upgrade(handle)` export does, which the host calls for each
//! carrier when it releases. `old.x` reads what the older copy held of `x`, when it
//! held one of the type the upgrade reads ([`releases::old_readable`]). When an
//! upgrade faults, the release is refused: every world is put back, and the mod runs
//! on at its version.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use patina_interp::world::alloc;
use patina_interp::{Memory, Trap, Val};
use patina_link::carry;
use patina_link::generic::calls::Router;
use patina_link::generic::releases;
use patina_sema::{Ty, UnitSig};

use super::{InterpMods, ModCode, Mods, carrier_world};
use crate::run::Tier;
use crate::run::interp::{Interp, Profile, Stop, UPGRADE_OLD};

/// What an upgrade reads of an older copy's var: none (the copy held no such var,
/// or not of the type read, its flat values all zero), its flat values, or its text.
pub(super) enum Old {
    None(Vec<Val>),
    Words(Vec<Val>),
    Text(Vec<u8>),
}

/// A mod's release on carriers: its next version's code, the router that routes
/// the code's calls, and each unit's version in the version running and in the next
/// (`GenericLinked::versions`, by unit).
pub struct Release<'c, 'v> {
    pub next: &'c ModCode,
    pub router: Router,
    pub was: &'v [u16],
    pub now: &'v [u16],
}

impl<'c> InterpMods<'c> {
    /// Mod `m` taken up at its next version on its carriers, its members answered as
    /// `profile` says ([`Release`]). When an upgrade faults, nothing changes and the
    /// carrier whose copy it was is given, with the fault ([`Stop::Fault`]; the
    /// fault's place is taken as a run's is).
    pub fn release(
        &mut self,
        m: usize,
        r: Release<'c, '_>,
        profile: &Profile,
    ) -> Result<(), (u64, Stop)> {
        let mods = self.mods.clone();
        let me = Rc::downgrade(&mods);
        let carries = mods.carries.clone();
        let mine: Vec<usize> = (0..mods.worlds.len())
            .filter(|w| mods.places[*w].0 == m)
            .collect();
        let old_router = mods.router.replace(r.router);
        let was_kept = mods.kept.borrow().clone();
        let sent = mods.host.borrow().outbox.len();
        let mut old = BTreeMap::new();
        for &w in &mine {
            let handle = mods.places[w].1.unwrap_or_default();
            let was = mods.worlds[w].borrow();
            let units = &r.next.compiled.units;
            let carried: BTreeSet<usize> = (was.carried.iter().flatten())
                .filter_map(|ci| units.iter().position(|u| u.name == was.units[*ci].name))
                .collect();
            let mut fresh = carrier_world(
                r.next,
                (w, handle, carried),
                &mods.host,
                profile,
                &me,
                &carries,
            );
            let now = mods.host.borrow().now;
            fresh.set_now(now);
            let carried = super::super::swap::carry_vars(
                (was.units, &was.world),
                (fresh.units, &mut fresh.world),
            );
            drop(was);
            if let Err(e) = carried {
                mods.host.borrow_mut().outbox.truncate(sent);
                self.put_back_release(old, old_router, was_kept);
                return Err((handle, Stop::Broken(e)));
            }
            old.insert(w, mods.worlds[w].replace(fresh));
        }
        for &w in &mine {
            let handle = mods.places[w].1.unwrap_or_default();
            if let Err(stop) = self.upgrade_copies(w, &old[&w], (r.was, r.now)) {
                mods.host.borrow_mut().outbox.truncate(sent);
                self.put_back_release(old, old_router, was_kept);
                return Err((handle, stop));
            }
        }
        for (w, mut was) in old {
            let mut now = self.mods.worlds[w].borrow_mut();
            now.take_tasks(&mut was.world);
        }
        // What the upgrades raised.
        self.in_run_after(Ok(())).map_err(|stop| (0, stop))
    }

    /// The worlds `old` put back, the router that routed them, and the copies the
    /// host kept then.
    fn put_back_release(
        &mut self,
        old: BTreeMap<usize, Interp<'c>>,
        router: Router,
        kept: BTreeSet<usize>,
    ) {
        self.mods.router.replace(router);
        self.mods.kept.replace(kept);
        for (w, was) in old {
            self.mods.worlds[w].replace(was);
        }
    }

    /// World `w`'s copies that an older version kept (`was`, by unit, against the
    /// world's `now`), each upgraded in a run of its own; `old` is the world as the
    /// older version held it. A world whose copies the host never kept has no older
    /// copy: its upgrades don't run, and the release keeps its copies at the new
    /// version, as a built module's `upgrade` saves what it loaded.
    fn upgrade_copies(
        &mut self,
        w: usize,
        old: &Interp<'c>,
        (was, now): (&[u16], &[u16]),
    ) -> Result<(), Stop> {
        if !self.mods.kept.borrow().contains(&w) {
            self.mods.kept.borrow_mut().insert(w);
            return Ok(());
        }
        let (units, carried) = {
            let world = self.mods.worlds[w].borrow();
            (world.units, world.carried.clone().unwrap_or_default())
        };
        for ci in carried {
            let u = &units[ci];
            let Some(up) = &u.upgrade else { continue };
            let kept = (old.units.iter().position(|o| o.name == u.name)).map_or(0, |oc| was[oc]);
            if !(kept > 0 && kept < now.get(ci).copied().unwrap_or(0)) {
                continue;
            }
            let reads = old_fields(old, u, &up.old_fields, &self.mods.worlds[w].borrow());
            *self.mods.reads.borrow_mut() = reads;
            let body = format!("{}.upgrade", u.name);
            let r = self.one_run(w, |me| me.transaction(|me| me.call(&body, &[]).map(|_| ())));
            self.mods.reads.borrow_mut().clear();
            r?;
        }
        Ok(())
    }
}

/// What unit `u`'s upgrade reads of its older copy in world `old`, by
/// `<Unit>.<name>`: each old field's value when the copy held a var of that name of
/// the type read ([`carry::saved_type`] the same), else none.
fn old_fields(
    old: &Interp<'_>,
    u: &UnitSig,
    fields: &[(String, Ty)],
    new: &Interp<'_>,
) -> BTreeMap<String, Old> {
    let held = old.units.iter().find(|o| o.name == u.name);
    let (op, np) = (&old.world.mod_.prelude, &new.world.mod_.prelude);
    fields
        .iter()
        .map(|(name, ty)| {
            let none = || {
                let zeros = (patina_ir::lower::flat(*ty).into_iter())
                    .map(|t| match t {
                        patina_ir::ValTy::I32 => Val::I32(0),
                        patina_ir::ValTy::I64 => Val::I64(0),
                        _ => Val::F64(0.0),
                    })
                    .collect();
                Old::None(zeros)
            };
            let key = format!("{}.{name}", u.name);
            let var = held.and_then(|o| o.vars.iter().find(|v| v.name == *name));
            let value = match var {
                Some(v)
                    if releases::old_readable(*ty)
                        && carry::saved_type(v.ty, op) == carry::saved_type(*ty, np) =>
                {
                    let vals = old.world.var(&u.name, name);
                    match ty {
                        Ty::Str | Ty::Text => old
                            .world
                            .m
                            .mem
                            .read(vals[0].i32() as u32, vals[1].i32() as u32)
                            .map_or_else(|_| none(), |b| Old::Text(b.to_vec())),
                        // By its case's name: the two builds may list them otherwise.
                        Ty::Enum(n) => {
                            let Ty::Enum(o) = v.ty else {
                                return (key, none());
                            };
                            let was = op.enums[usize::from(o)].cases.get(vals[0].i32() as usize);
                            (np.enums[usize::from(*n)].cases.iter())
                                .position(|c| Some(c) == was)
                                .map_or_else(none, |c| Old::Words(vec![Val::I32(c as i32)]))
                        }
                        _ => Old::Words(vals),
                    }
                }
                _ => none(),
            };
            (key, value)
        })
        .collect()
}

impl Mods<'_> {
    /// An upgrade's `old.…` ([`UPGRADE_OLD`]), from what the release in progress
    /// read of the older copy: whether it is there, then its flat values; text put
    /// in the caller's memory.
    pub(super) fn old_field(
        &self,
        name: &str,
        mem: &mut Memory,
        heap: &mut u32,
    ) -> Option<Result<Vec<Val>, Trap>> {
        let key = name.strip_prefix(UPGRADE_OLD)?;
        let reads = self.reads.borrow();
        Some(Ok(match reads.get(key)? {
            Old::None(zeros) => std::iter::once(Val::I32(0))
                .chain(zeros.iter().copied())
                .collect(),
            Old::Words(vals) => std::iter::once(Val::I32(1))
                .chain(vals.iter().copied())
                .collect(),
            Old::Text(bytes) => {
                let p = alloc(heap, mem, (bytes.len() as u32).max(1), 1);
                if let Err(t) = mem.write(p, bytes) {
                    return Some(Err(t));
                }
                vec![
                    Val::I32(1),
                    Val::I32(p as i32),
                    Val::I32(bytes.len() as i32),
                ]
            }
        }))
    }
}
