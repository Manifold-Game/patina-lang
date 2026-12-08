//! The wasmi tier on the net host: the built component's core module, run as the
//! net host runs it.
//!
//! The host keeps each part's copy on each node as bytes (`instances.load`,
//! `instances.save`), and the module loads the copies a run is about when it begins
//! and saves them when it ends. So one instance serves every node: a run about node
//! 1 and the next about node 2 run in the same instance, and a reload is only fresh
//! instances, the copies, the wakes and the keys listened for staying with the host.
//!
//! A call onto another node's part (`mods.call`) is routed by the [`Router`], which
//! refuses a call back into a run in progress, and served (`serve`) inside the
//! caller's run, in an instance of its own: the instances are a pool, one for each
//! depth of calls in progress, so a call never runs over the memory of a run it is
//! inside. What a run sends past its node (`mods.raise`, `tasks.send`) waits in the
//! [`Outbox`] until the outermost run ends, then goes to each listener's `deliver`.
//!
//! Every run is a transaction (`transactions.begin`, `transactions.end`), and a call
//! that can fail is one inside it. The host keeps what a transaction may change,
//! the copies, the wakes, the keys listened for and the outbox's length, as they
//! were at its begin ([`Level`]); one undone puts them back, and so does a run that
//! traps, for every level.

mod imports;

use std::collections::{BTreeMap, BTreeSet};

use patina_link::generic::calls::Router;
use patina_link::generic::sites::SiteTable;
use patina_toy::run::outbox::{Outbox, Sent};
use wasmi::{Engine, Memory, Module, Store, TypedFunc};

use super::{NodeTier, Stop};

/// How many calls may be in progress one inside another: the pool's instances.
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
    serve: Option<Serve>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

/// What a transaction may change, as it was at its begin.
#[derive(Clone)]
struct Level {
    copies: BTreeMap<(String, u64), Vec<u8>>,
    wakes: BTreeMap<u64, i64>,
    listening: BTreeMap<u64, Vec<u64>>,
    sent: usize,
}

/// What the net host's imports read and write.
struct Host {
    lines: Vec<String>,
    /// What the module said through `log.fault` before it trapped: its site's place,
    /// then its reason.
    fault: Option<String>,
    /// The module's site table, which a fault's site is read in.
    sites: SiteTable,
    now: i64,
    /// Each node's handle and the parts it carries, by name, in the order made.
    nodes: Vec<(u64, BTreeSet<String>)>,
    /// Each part's copy on each node, by the part's name and the node's handle.
    copies: BTreeMap<(String, u64), Vec<u8>>,
    /// What each node last gave `tasks.wake`.
    wakes: BTreeMap<u64, i64>,
    /// The keys each node's paused calls wait for an answer on (`tasks.listen`).
    listening: BTreeMap<u64, Vec<u64>>,
    router: Router,
    /// The pool: the instance for each depth of calls in progress.
    pool: Vec<Exports>,
    /// What the runs sent past their nodes, until the outermost run ends.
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
}

/// The core module on wasmi, a pool of instances over the host's copies.
pub struct NetWasm {
    engine: Engine,
    module: Module,
    store: Store<Host>,
}

impl NetWasm {
    /// The core module `core` of mod `mod_id`, whose call table is `table`, on
    /// `nodes` (each node's handle and the parts it carries, by name).
    pub fn new(
        core: &[u8],
        mod_id: &str,
        table: patina_link::generic::calls::CallTable,
        nodes: Vec<(u64, BTreeSet<String>)>,
    ) -> Result<NetWasm, String> {
        let engine = Engine::default();
        let module =
            Module::new(&engine, core).map_err(|e| format!("wasmi refuses the module: {e}"))?;
        let mut router = Router::by_handle();
        router.register(mod_id, &BTreeMap::new(), table)?;
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites: SiteTable::of(core),
            now: 0,
            nodes,
            copies: BTreeMap::new(),
            wakes: BTreeMap::new(),
            listening: BTreeMap::new(),
            router,
            pool: Vec::new(),
            outbox: Outbox::default(),
            levels: Vec::new(),
        };
        let mut store = Store::new(&engine, host);
        imports::fill_pool(&engine, &module, &mut store)?;
        Ok(NetWasm {
            engine,
            module,
            store,
        })
    }

    /// A run about node `node`: the router told it runs, `f` called on the pool's
    /// first instance, then what the run sent handed on, each delivery a run of its
    /// own. A run that traps keeps nothing: its transactions undone, what it sent
    /// dropped.
    fn in_run<T>(
        &mut self,
        node: u64,
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<T, wasmi::Error>,
    ) -> Result<T, Stop> {
        let v = self.one_run(node, f)?;
        self.hand_on()?;
        Ok(v)
    }

    /// What the runs sent past their nodes handed on, in order: each answer to the
    /// nodes that listen for its key, a run of its own each.
    fn hand_on(&mut self) -> Result<(), Stop> {
        while let Some(sent) = self.store.data_mut().outbox.take_next() {
            // An event of another mod: the net runs one mod, so none hears it.
            let Sent::Answer { key, payload } = sent else {
                continue;
            };
            let to: Vec<u64> = (self.store.data().listening.iter())
                .filter(|(_, keys)| keys.contains(&key))
                .map(|(h, _)| *h)
                .collect();
            for h in to {
                self.one_run(h, |st, e| {
                    let deliver = e.deliver.ok_or_else(|| wasmi::Error::new("no `deliver`"))?;
                    let (p, n) = imports::put(&mut *st, e, &payload)?;
                    deliver.call(st, (h as i64, key as i64, p, n))
                })?;
            }
        }
        Ok(())
    }

    /// `f`, as a run about node `node`, without handing on what it sent.
    fn one_run<T>(
        &mut self,
        node: u64,
        f: impl FnOnce(&mut Store<Host>, &Exports) -> Result<T, wasmi::Error>,
    ) -> Result<T, Stop> {
        let h = self.store.data_mut();
        h.router.clear();
        h.router.enter(0, node).map_err(Stop::Broken)?;
        let before = h.level();
        h.levels.clear();
        let e = h.pool[0].clone();
        let r = f(&mut self.store, &e);
        let h = self.store.data_mut();
        h.router.clear();
        h.levels.clear();
        if r.is_err() {
            h.put_back(before);
        }
        r.map_err(|_| Stop::Fault)
    }
}

impl NodeTier for NetWasm {
    fn set_now(&mut self, beat: i64) {
        self.store.data_mut().now = beat;
    }

    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop> {
        let entry = entry.to_string();
        self.in_run(node, |st, e| {
            let (p, n) = imports::put(&mut *st, e, entry.as_bytes())?;
            e.run.call(st, (p, n, node as i64))
        })
    }

    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop> {
        self.in_run(node, |st, e| e.resume.call(st, (node as i64, now)))
    }

    fn wake(&self, node: u64) -> i64 {
        self.store.data().wakes.get(&node).copied().unwrap_or(-1)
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
            pool: Vec::new(),
            outbox: Outbox::default(),
            levels: Vec::new(),
        };
        self.store = Store::new(&self.engine, host);
        imports::fill_pool(&self.engine, &self.module, &mut self.store)
    }

    fn gone(&mut self, node: u64) -> Result<(), Stop> {
        let h = self.store.data_mut();
        h.nodes.retain(|(n, _)| *n != node);
        h.copies.retain(|(_, n), _| *n != node);
        h.wakes.remove(&node);
        h.listening.remove(&node);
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
}
