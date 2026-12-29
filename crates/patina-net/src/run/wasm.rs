//! The wasmi tier on the net host: the built components' core modules, run as the
//! net host runs them.
//!
//! The host keeps each part's copy on each node as bytes (`instances.load`,
//! `instances.save`), and a mod's module loads the copies a run is about when it
//! begins and saves them when it ends. So one instance of a mod serves every node: a
//! run about node 1 and the next about node 2 run in the same instance, and a reload
//! is only fresh instances, the copies, the wakes and the keys listened for staying
//! with the host. What a module asks of the host is the mod's whose run is innermost
//! ([`Router::innermost`]): its copies, its wakes, its keys and its sites are its own.
//!
//! A call onto another node's part, or another mod's (`mods.call`), is routed by the
//! [`Router`], which refuses a call back into a run in progress, and served (`serve`)
//! inside the caller's run, in an instance of its own: each mod's instances are a
//! pool, one for each depth of calls in progress, so a call never runs over the
//! memory of a run it is inside. What a run sends past its node (`tasks.send`) or
//! its mod (`mods.raise`) waits in the [`Outbox`] until the outermost run ends, then
//! goes to each listener's `deliver`, or to the `hear` of each other mod that hears
//! the event, about the node it was raised about.
//!
//! Every run is a transaction (`transactions.begin`, `transactions.end`), and a call
//! that can fail is one inside it. The host keeps what a transaction may change,
//! the copies, the wakes, the keys listened for and the outbox's length, as they
//! were at its begin ([`Level`]); one undone puts them back, and so does a run that
//! traps, for every level.
//!
//! A release takes up the first mod's next build: a pool of its module, the router
//! the build's table gives, then its `upgrade(handle)` called for each node in turn,
//! a run of its own each. When one traps, everything is put back as it was before
//! the release.

mod imports;

use std::collections::{BTreeMap, BTreeSet};

use patina_link::generic::calls::Router;
use patina_link::generic::sites::SiteTable;
use patina_toy::run::outbox::{Outbox, Sent};
use wasmi::{Engine, Memory, Module, Store, TypedFunc};

use super::build::Program;
use super::{NodeTier, Stop, entry_of};

/// How many calls may be in progress one inside another: each mod's pool's
/// instances.
pub const POOL: usize = 8;

/// `serve(unit, function, handle, args, len) -> answer`: the core function of the
/// `serve` export, giving its return area: the result's case, then its bytes' place
/// and length.
type Serve = TypedFunc<(i64, i64, i64, i32, i32), i32>;

/// One instance's exports.
#[derive(Clone)]
struct Exports {
    memory: Memory,
    /// `run(entry, len, handle) -> answer`.
    run: TypedFunc<(i32, i32, i64), i64>,
    /// `resume(handle, now)`.
    resume: TypedFunc<(i64, i64), ()>,
    /// `deliver(handle, key, payload, len)`: an answer a paused call listens for.
    deliver: Option<TypedFunc<(i64, i64, i32, i32), ()>>,
    /// `hear(event, handle, payload, len)`: another mod's event.
    hear: Option<TypedFunc<(i64, i64, i32, i32), ()>>,
    /// `upgrade(handle)`: the copies on a node that an older release kept, upgraded.
    upgrade: Option<TypedFunc<i64, ()>>,
    serve: Option<Serve>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

/// A part's copy on a node: the part's mod (its index), its name, the node's handle.
type CopyKey = (usize, String, u64);

/// What a transaction may change, as it was at its begin.
#[derive(Clone)]
struct Level {
    copies: BTreeMap<CopyKey, Vec<u8>>,
    wakes: BTreeMap<(usize, u64), i64>,
    listening: BTreeMap<(usize, u64), Vec<u64>>,
    sent: usize,
}

/// What the net host's imports read and write.
struct Host {
    lines: Vec<String>,
    /// What a module said through `log.fault` before it trapped: its site's place,
    /// then its reason.
    fault: Option<String>,
    /// Each mod's site table, which a fault's site is read in.
    sites: Vec<SiteTable>,
    now: i64,
    /// Each node's handle and the parts it carries, by identity (`bells::Bell`), in
    /// the order made: what `find.all` and `instances.load` match exactly.
    nodes: Vec<(u64, BTreeSet<String>)>,
    /// Each part's copy on each node.
    copies: BTreeMap<CopyKey, Vec<u8>>,
    /// What each mod last gave `tasks.wake` for each node.
    wakes: BTreeMap<(usize, u64), i64>,
    /// The keys each mod's paused calls on each node wait for an answer on
    /// (`tasks.listen`).
    listening: BTreeMap<(usize, u64), Vec<u64>>,
    router: Router,
    /// Each mod's pool: its instance for each depth of calls in progress.
    pools: Vec<Vec<Exports>>,
    /// What the runs sent past their nodes and mods, until the outermost run ends.
    outbox: Outbox,
    /// The open transactions, outermost first.
    levels: Vec<Level>,
}

impl Host {
    /// What a transaction may change, as it is now.
    fn level(&self) -> Level {
        Level {
            copies: self.copies.clone(),
            wakes: self.wakes.clone(),
            listening: self.listening.clone(),
            sent: self.outbox.len(),
        }
    }

    /// `level` put back.
    fn put_back(&mut self, level: Level) {
        self.copies = level.copies;
        self.wakes = level.wakes;
        self.listening = level.listening;
        self.outbox.truncate(level.sent);
    }

    /// The mod whose run is innermost: whose copies, wakes and sites a module's call
    /// of the host's means.
    fn calling(&self) -> usize {
        self.router.innermost().map_or(0, |(m, _)| m)
    }
}

/// The mods' core modules on wasmi, a pool of instances of each over the host's
/// copies.
pub struct NetWasm {
    engine: Engine,
    /// The mods' ids, in the order they load.
    ids: Vec<String>,
    /// Each mod's module, as it runs now.
    modules: Vec<Module>,
    store: Store<Host>,
    /// The first mod's later builds, each with the router its table gives, in the
    /// order the releases take them up.
    releases: std::collections::VecDeque<(Vec<u8>, Router)>,
}

impl NetWasm {
    /// `program`'s mods at their first builds, on the program's nodes.
    pub fn new(program: &Program) -> Result<NetWasm, String> {
        let engine = Engine::default();
        let module = |core: &[u8]| {
            Module::new(&engine, core).map_err(|e| format!("wasmi refuses the module: {e}"))
        };
        let firsts: Vec<&[u8]> = (program.mods.iter())
            .map(|m| m.versions[0].linked.core.as_slice())
            .collect();
        let modules = firsts
            .iter()
            .map(|c| module(c))
            .collect::<Result<Vec<_>, _>>()?;
        let nodes = program.node_identities()?;
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites: firsts.iter().map(|c| SiteTable::of(c)).collect(),
            now: 0,
            nodes,
            copies: BTreeMap::new(),
            wakes: BTreeMap::new(),
            listening: BTreeMap::new(),
            router: program.router(0)?,
            pools: Vec::new(),
            outbox: Outbox::default(),
            levels: Vec::new(),
        };
        let mut store = Store::new(&engine, host);
        for m in &modules {
            let pool = imports::pool(&engine, m, &mut store)?;
            store.data_mut().pools.push(pool);
        }
        let first = &program.mods[0];
        let releases = (1..first.versions.len())
            .map(|v| Ok((first.versions[v].linked.core.clone(), program.router(v)?)))
            .collect::<Result<_, String>>()?;
        Ok(NetWasm {
            engine,
            ids: program.mods.iter().map(|m| m.id.clone()).collect(),
            modules,
            store,
            releases,
        })
    }

    /// A run of mod `m` about node `node`: the router told it runs, `f` called on
    /// the mod's pool's first instance, then what the run sent handed on, each
    /// delivery a run of its own. A run that traps keeps nothing: its transactions
    /// undone, what it sent dropped.
    fn in_run<T>(
        &mut self,
        (m, node): (usize, u64),
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<T, wasmi::Error>,
    ) -> Result<T, Stop> {
        let v = self.one_run((m, node), f)?;
        self.hand_on()?;
        Ok(v)
    }

    /// What the runs sent past their nodes and mods handed on, in order, each
    /// delivery a run of its own whose sends join the queue: an event to the `hear`
    /// of every other mod that hears it, about the node it was raised about; an
    /// answer to each mod's paused calls on each node that listen for its key.
    fn hand_on(&mut self) -> Result<(), Stop> {
        while let Some(sent) = self.store.data_mut().outbox.take_next() {
            match sent {
                Sent::Raised {
                    from,
                    event,
                    handle,
                    payload,
                } => {
                    for to in self.store.data().router.hearers(from, event) {
                        self.deliver((to.module, handle), &to.by, |st, e| {
                            let hear = e.hear.ok_or_else(|| wasmi::Error::new("no `hear`"))?;
                            let (p, n) = imports::put(&mut *st, e, &payload)?;
                            hear.call(st, (to.handler as i64, handle as i64, p, n))
                        })?;
                    }
                }
                Sent::Answer { key, payload } => {
                    let to: Vec<(usize, u64)> = (self.store.data().listening.iter())
                        .filter(|(_, keys)| keys.contains(&key))
                        .map(|(at, _)| *at)
                        .collect();
                    for (m, h) in to {
                        self.deliver((m, h), "a waiting call's answer", |st, e| {
                            let deliver =
                                e.deliver.ok_or_else(|| wasmi::Error::new("no `deliver`"))?;
                            let (p, n) = imports::put(&mut *st, e, &payload)?;
                            deliver.call(st, (h as i64, key as i64, p, n))
                        })?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Something handed on to `by`, of mod `m` about node `node`, as a run of its own.
    /// One that faults undoes itself alone, and is kept beside the others.
    fn deliver(
        &mut self,
        at: (usize, u64),
        by: &str,
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<(), wasmi::Error>,
    ) -> Result<(), Stop> {
        let r = self.one_run(at, f);
        if r != Err(Stop::Fault) {
            return r;
        }
        let h = self.store.data_mut();
        let why = h.fault.take();
        h.outbox.faulted(by, why);
        Ok(())
    }

    /// `f`, as a run of mod `m` about node `node`, without handing on what it sent.
    fn one_run<T>(
        &mut self,
        (m, node): (usize, u64),
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<T, wasmi::Error>,
    ) -> Result<T, Stop> {
        let h = self.store.data_mut();
        h.router.clear();
        h.router.enter(m, node).map_err(Stop::Broken)?;
        let (before, printed) = (h.level(), h.lines.len());
        h.levels.clear();
        let e = h.pools[m][0].clone();
        let r = f(&mut self.store, &e);
        let h = self.store.data_mut();
        // What the host refused, when the module said nothing.
        if let Err(e) = &r
            && h.fault.is_none()
            && e.as_trap_code().is_none()
        {
            h.fault = Some(e.to_string());
        }
        h.router.clear();
        h.levels.clear();
        if r.is_err() {
            h.put_back(before);
            patina_toy::run::mark_undone(&mut h.lines[printed..]);
        }
        r.map_err(|_| Stop::Fault)
    }

    /// The first mod's next build taken up: its module, a pool of it, its site
    /// table and the router of its table; then every node's copies upgraded. The
    /// node whose upgrade trapped, if one did.
    fn take_up(&mut self, core: &[u8], router: Router) -> Result<(), (u64, Stop)> {
        let broken = |e: String| (0, Stop::Broken(e));
        let module = Module::new(&self.engine, core)
            .map_err(|e| broken(format!("wasmi refuses the module: {e}")))?;
        let pool = imports::pool(&self.engine, &module, &mut self.store).map_err(broken)?;
        let h = self.store.data_mut();
        h.pools[0] = pool;
        h.sites[0] = SiteTable::of(core);
        h.router = router;
        self.modules[0] = module;
        let nodes: Vec<u64> = self.store.data().nodes.iter().map(|(n, _)| *n).collect();
        for node in nodes {
            self.one_run((0, node), |st, e| {
                let upgrade = e.upgrade.ok_or_else(|| wasmi::Error::new("no `upgrade`"))?;
                upgrade.call(st, node as i64)
            })
            .map_err(|stop| (node, stop))?;
        }
        Ok(())
    }
}

impl NodeTier for NetWasm {
    fn set_now(&mut self, beat: i64) {
        self.store.data_mut().now = beat;
    }

    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop> {
        let ids: Vec<&str> = self.ids.iter().map(String::as_str).collect();
        let (m, body) = entry_of(&ids, entry).map_err(Stop::Broken)?;
        let body = body.to_string();
        self.in_run((m, node), |st, e| {
            let (p, n) = imports::put(&mut *st, e, body.as_bytes())?;
            e.run.call(st, (p, n, node as i64))
        })
    }

    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop> {
        for m in 0..self.ids.len() {
            let wake = self.store.data().wakes.get(&(m, node)).copied();
            if (0..=now).contains(&wake.unwrap_or(-1)) {
                self.in_run((m, node), |st, e| e.resume.call(st, (node as i64, now)))?;
            }
        }
        Ok(())
    }

    fn wake(&self, node: u64) -> i64 {
        (self.store.data().wakes.iter())
            .filter(|((_, n), at)| *n == node && **at >= 0)
            .map(|(_, at)| *at)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        let old = self.store.data();
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites: old.sites.clone(),
            now: old.now,
            nodes: old.nodes.clone(),
            copies: old.copies.clone(),
            wakes: old.wakes.clone(),
            listening: old.listening.clone(),
            router: old.router.clone(),
            pools: Vec::new(),
            outbox: Outbox::default(),
            levels: Vec::new(),
        };
        self.store = Store::new(&self.engine, host);
        for m in &self.modules {
            let pool = imports::pool(&self.engine, m, &mut self.store)?;
            self.store.data_mut().pools.push(pool);
        }
        Ok(())
    }

    fn release(&mut self) -> Result<(), (u64, Stop)> {
        let Some((core, router)) = self.releases.pop_front() else {
            return Err((0, Stop::Broken("a release with no next version".into())));
        };
        let h = self.store.data();
        let kept = (
            h.level(),
            h.pools[0].clone(),
            h.sites[0].clone(),
            h.router.clone(),
        );
        let module = self.modules[0].clone();
        let r = self.take_up(&core, router);
        if r.is_err() {
            // Refused: every copy, the module and the router as they were.
            let (level, pool, sites, router) = kept;
            let h = self.store.data_mut();
            h.put_back(level);
            (h.pools[0], h.sites[0], h.router) = (pool, sites, router);
            self.modules[0] = module;
        }
        r?;
        self.hand_on().map_err(|stop| (0, stop))
    }

    fn gone(&mut self, node: u64) -> Result<(), Stop> {
        let h = self.store.data_mut();
        h.nodes.retain(|(n, _)| *n != node);
        h.copies.retain(|(_, _, n), _| *n != node);
        h.wakes.retain(|(_, n), _| *n != node);
        h.listening.retain(|(_, n), _| *n != node);
        let key = patina_ir::carrier_gone_key(node as i64) as u64;
        h.outbox.send(Sent::Answer {
            key,
            payload: Vec::new(),
        });
        self.hand_on()
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.store.data_mut().lines)
    }

    fn take_fault(&mut self) -> Option<String> {
        self.store.data_mut().fault.take()
    }

    fn take_faulted(&mut self) -> Vec<String> {
        self.store.data_mut().outbox.take_faults()
    }
}
