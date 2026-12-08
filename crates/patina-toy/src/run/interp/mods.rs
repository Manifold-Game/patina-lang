//! Several mods on the interpreter, each its own world, sharing one toy host.
//!
//! Each mod is checked by the database against the interfaces of the mods it uses
//! ([`crate::mods::analyse_all`]) and lowered here; the call ABI's code is the
//! generic backend's ([`CallAbi`]), its three low-level calls answered by this tier
//! as the toy host answers the built modules': a call is routed by the
//! [`Router`] to the world that serves it, whose served function runs as a run of
//! its own. When it returned, what it raised is heard and its persisted vars are
//! saved; when it failed, or trapped, the world is put back as it was before the
//! call (its memory, its log and the tasks it started).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use patina_backend::BodyRef;
use patina_db::Analysis;
use patina_interp::front::{Compiled, Typed};
use patina_interp::world::alloc;
use patina_interp::{Memory, Trap, Val};
use patina_link::generic::calls::{self, CallAbi, CallTable, OwnOffers, Router};

use super::{Host, Interp, Refused, Stop, Tier};

/// One mod of several, lowered for this tier, and the call table its code makes.
pub fn compile_mod(analysis: &Analysis) -> Result<(Compiled, CallTable), Refused> {
    let own = analysis
        .units
        .iter()
        .take_while(|u| u.foreign.is_none())
        .count();
    let typed = Typed {
        src: analysis
            .files
            .first()
            .map(|(_, t, _)| t.clone())
            .unwrap_or_default(),
        diagnostics: Vec::new(),
        units: analysis.units.clone(),
        prelude: analysis.prelude.clone(),
        conserved: analysis.conserved.clone(),
        bodies: analysis
            .bodies
            .iter()
            .map(|(ci, which, body, _)| {
                let waits = matches!(which, BodyRef::Fn(fi) if analysis.units[*ci].fns[*fi].waits);
                (*ci, body.clone(), waits)
            })
            .collect(),
    };
    let checked = typed.lower();
    let Some(mut c) = checked.compiled else {
        return Err(Refused::Mistakes(checked.diagnostics));
    };
    patina_link::generic::trait_fns(&mut c.module, &c.prelude).map_err(Refused::Broken)?;
    let (units, foreign) = c.units.split_at(own);
    let abi = CallAbi {
        mod_id: &analysis.mod_id,
        prelude: &c.prelude,
        units,
        foreign,
        own: OwnOffers::Remote,
        by_handle: false,
    };
    let table = abi.table(&c.module);
    let fs = abi.functions(&c.module, false).map_err(Refused::Broken)?;
    c.module.functions.extend(fs);
    c.units.truncate(own);
    c.layouts.truncate(own);
    let decoders = patina_link::generic::event_decoders(&c.module, &c.units, &c.prelude);
    c.module.functions.extend(decoders);
    Ok((c, table))
}

/// The worlds of mods running together, and the router between them.
struct Mods<'c> {
    worlds: Vec<RefCell<Interp<'c>>>,
    ids: Vec<String>,
    router: RefCell<Router>,
    host: Rc<RefCell<Host>>,
}

/// Mods running together on the interpreter: a [`Tier`] whose bodies are named by
/// their mod (`door::Door.start`).
pub struct InterpMods<'c> {
    mods: Rc<Mods<'c>>,
}

/// A refusal that traps the run: a fault, as a wasm trap is.
fn fault(why: String) -> Trap {
    Trap::Wasm(why)
}

/// The string at `p`, `n` bytes long.
fn text(mem: &Memory, p: Val, n: Val) -> Result<String, Trap> {
    Ok(String::from_utf8_lossy(mem.read(p.i32() as u32, n.i32() as u32)?).into_owned())
}

impl<'c> InterpMods<'c> {
    /// `compiled` (each mod with its id, lowered by [`compile_mod`]) in worlds of
    /// their own sharing one host whose store is `store`, their calls routed by
    /// `router`, where each is registered in this order.
    pub fn new(
        compiled: &'c [(String, Compiled)],
        router: Router,
        store: BTreeMap<String, i64>,
    ) -> InterpMods<'c> {
        let host = Rc::new(RefCell::new(Host {
            store,
            ..Host::default()
        }));
        let mods = Rc::new_cyclic(|me: &Weak<Mods<'c>>| {
            let worlds = compiled
                .iter()
                .enumerate()
                .map(|(i, (id, c))| {
                    let mut w = Interp::on(c, host.clone(), i, id);
                    let me = me.clone();
                    w.world.m.host.calls = Some(Box::new(move |name, args, mem, heap| {
                        let mods = me.upgrade()?;
                        mods.answer(name, args, mem, heap)
                    }));
                    w.load_saved();
                    RefCell::new(w)
                })
                .collect();
            Mods {
                worlds,
                ids: compiled.iter().map(|(id, _)| id.clone()).collect(),
                router: RefCell::new(router),
                host: host.clone(),
            }
        });
        InterpMods { mods }
    }

    /// Mod `m`'s `f`, as a run of the mod's: the router told it runs.
    fn in_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Interp<'c>) -> Result<T, Stop>,
    ) -> Result<T, Stop> {
        let mut router = self.mods.router.borrow_mut();
        router.clear();
        router.enter(m).map_err(Stop::Broken)?;
        drop(router);
        let r = f(&mut self.mods.worlds[m].borrow_mut());
        self.mods.router.borrow_mut().clear();
        r
    }
}

impl Mods<'_> {
    /// A call the mod's code makes of what its own backend's link would give it:
    /// [`calls::CALL`], [`calls::THINGS`], [`patina_ir::MOD_LOADED`], and finding
    /// carriers ([`super::find`]).
    fn answer(
        &self,
        name: &str,
        args: &[Val],
        mem: &mut Memory,
        heap: &mut u32,
    ) -> Option<Result<Vec<Val>, Trap>> {
        Some(match name {
            calls::CALL => self.call(args, mem, heap),
            calls::THINGS => {
                // One entity here carries every mod's units.
                let offers = self.router.borrow().offers(args[0].i64() as u64);
                let p = alloc(heap, mem, (offers.len() as u32 * 16).max(8), 8);
                let mut out = Ok(vec![Val::I32(p as i32), Val::I32(offers.len() as i32)]);
                for (k, (_, unit)) in offers.iter().enumerate() {
                    let at = p + 16 * k as u32;
                    if let Err(e) = mem
                        .write(at, &0u64.to_le_bytes())
                        .and_then(|()| mem.write(at + 8, &unit.to_le_bytes()))
                    {
                        out = Err(e);
                    }
                }
                out
            }
            patina_ir::MOD_LOADED => text(mem, args[0], args[1])
                .map(|m| vec![Val::I32(i32::from(self.router.borrow().loaded(&m)))]),
            _ => return super::find(name, args, mem, heap),
        })
    }

    /// [`calls::CALL`]: routed to the world that serves it, which serves it in a run
    /// of its own; its answer's bytes put in the caller's memory.
    fn call(&self, args: &[Val], mem: &mut Memory, heap: &mut u32) -> Result<Vec<Val>, Trap> {
        let (unit, function, handle) = (args[0].i64(), args[1].i64(), args[2].i64());
        let bytes = mem
            .read(args[3].i32() as u32, args[4].i32() as u32)?
            .to_vec();
        let target = self
            .router
            .borrow()
            .route(unit as u64, function as u64)
            .map_err(fault)?;
        self.router.borrow_mut().enter(target).map_err(fault)?;
        let mut world = self.worlds[target].try_borrow_mut().map_err(|_| {
            fault(format!(
                "a call into `{}`, which is running",
                self.ids[target]
            ))
        })?;
        let answer = world.serve(unit, function, handle, &bytes);
        drop(world);
        self.router.borrow_mut().leave();
        let (ok, out) = answer?;
        let p = alloc(heap, mem, (out.len() as u32).max(1), 8);
        mem.write(p, &out)?;
        Ok(vec![
            Val::I32(i32::from(ok)),
            Val::I32(p as i32),
            Val::I32(out.len() as i32),
        ])
    }
}

impl Interp<'_> {
    /// Another mod's call of this one's function, `args` its arguments' bytes: a run
    /// of its own ([`calls::SERVE`]), kept when the function returned, and undone
    /// when it failed or trapped. Whether it returned, and its answer's bytes.
    fn serve(
        &mut self,
        unit: i64,
        function: i64,
        handle: i64,
        args: &[u8],
    ) -> Result<(bool, Vec<u8>), Trap> {
        let before = (
            self.world.m.mem.clone(),
            self.world.m.globals.clone(),
            self.world.m.host.heap,
            self.world.m.host.log.len(),
            self.seen,
            self.world.tasks.len(),
        );
        // A transaction inside the caller's: undone when the call fails.
        self.host.borrow_mut().ledger.begin();
        let p = self.world.m.host.alloc_bytes(&mut self.world.m.mem, args);
        self.world.m.fuel = 10_000_000;
        let ctx = self.world.m.host.ctx as i32;
        let r = self.world.m.call(
            calls::SERVE,
            &[
                Val::I32(ctx),
                Val::I64(unit),
                Val::I64(function),
                Val::I64(handle),
                Val::I32(p as i32),
                Val::I32(args.len() as i32),
            ],
        );
        let answer = r.and_then(|v| {
            let bytes = self
                .world
                .m
                .mem
                .read(v[1].i32() as u32, v[2].i32() as u32)?
                .to_vec();
            Ok((v[0].i32() == 1, bytes))
        });
        match answer {
            Ok((true, bytes)) => {
                self.settle();
                self.finish().map_err(|s| match s {
                    Stop::Fault => fault("a hearer of what the call raised faulted".into()),
                    Stop::Broken(e) => Trap::Host(e),
                })?;
                Ok((true, bytes))
            }
            other => {
                self.host.borrow_mut().ledger.end(false);
                let (mem, globals, heap, log, seen, tasks) = before;
                self.world.m.mem = mem;
                self.world.m.globals = globals;
                self.world.m.host.heap = heap;
                self.world.m.host.log.truncate(log);
                self.world.m.host.spawned.clear();
                self.seen = seen;
                self.world.tasks.truncate(tasks);
                other
            }
        }
    }
}

impl Tier for InterpMods<'_> {
    fn set_now(&mut self, tick: i64) {
        for w in &self.mods.worlds {
            w.borrow_mut().set_now(tick);
        }
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        let (m, name) = crate::mods::split_entry(entry)
            .ok_or_else(|| Stop::Broken(format!("`{entry}` names no mod")))?;
        let i = self
            .mods
            .ids
            .iter()
            .position(|id| id == m)
            .ok_or_else(|| Stop::Broken(format!("no mod `{m}` is loaded")))?;
        let name = name.to_string();
        self.in_run(i, |w| w.run(&name))
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        for m in 0..self.mods.worlds.len() {
            let due = (0..=now).contains(&self.mods.worlds[m].borrow().wake());
            if due {
                self.in_run(m, |w| w.resume(now))?;
            }
        }
        Ok(())
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        for m in 0..self.mods.worlds.len() {
            self.in_run(m, |w| w.fire(event, payload))?;
        }
        Ok(())
    }

    fn wake(&self) -> i64 {
        (self.mods.worlds.iter())
            .map(|w| w.borrow().wake())
            .filter(|w| *w >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn swap(&mut self) -> Result<(), String> {
        Err("mods running together aren't swapped".into())
    }

    fn release(&mut self) -> Result<(), String> {
        Err("mods running together aren't released".into())
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.mods.host.borrow_mut().lines)
    }

    fn store(&self) -> BTreeMap<String, i64> {
        self.mods.host.borrow().store.clone()
    }

    fn ledger(&self) -> BTreeMap<String, i64> {
        self.mods.host.borrow().ledger.cells()
    }
}
