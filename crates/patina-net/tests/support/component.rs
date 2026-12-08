//! The third runner: the built component on wasmtime, its imports answered through
//! the component model from the net host's WIT. Where the core module on wasmi
//! agrees with the interpreter and this doesn't, the component's glue is wrong.
//!
//! As on wasmi ([`patina_net::run::wasm`]), the host keeps each part's copy on each
//! node as bytes, and the instances are a pool, one for each depth of calls in
//! progress: a component instance is never entered again while it runs.

use std::collections::{BTreeMap, BTreeSet};

use patina_link::generic::calls::{CallTable, Router};
use patina_link::generic::sites::SiteTable;
use patina_net::run::{NodeTier, Stop};
use patina_toy::run::outbox::{Outbox, Sent};
use wasmtime::component::{Component, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store, StoreContextMut};

/// How many calls may be in progress one inside another.
const POOL: usize = patina_net::run::wasm::POOL;

type Answer = Result<Vec<u8>, Vec<u8>>;
type Cx<'a> = StoreContextMut<'a, Host>;
/// `deliver(handle, key, payload)`: an answer a paused call listens for.
type Deliver = TypedFunc<(u64, u64, Vec<u8>), ()>;
/// `serve(unit, function, handle, args)`: a call routed to the mod, answered.
type Serve = TypedFunc<(u64, u64, u64, Vec<u8>), (Answer,)>;

/// One instance's exports.
#[derive(Clone, Copy)]
struct Exports {
    run: TypedFunc<(String, u64), (i64,)>,
    resume: TypedFunc<(u64, i64), ()>,
    deliver: Option<Deliver>,
    serve: Option<Serve>,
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
pub struct Host {
    lines: Vec<String>,
    /// What the component said through `log.fault` before it trapped: its site's
    /// place, then its reason.
    fault: Option<String>,
    /// The component's site table, which a fault's site is read in.
    sites: SiteTable,
    now: i64,
    nodes: Vec<(u64, BTreeSet<String>)>,
    copies: BTreeMap<(String, u64), Vec<u8>>,
    wakes: BTreeMap<u64, i64>,
    listening: BTreeMap<u64, Vec<u64>>,
    router: Router,
    pool: Vec<Exports>,
    outbox: Outbox,
    levels: Vec<Level>,
}

impl Host {
    fn level(&self) -> Level {
        Level {
            copies: self.copies.clone(),
            wakes: self.wakes.clone(),
            listening: self.listening.clone(),
            sent: self.outbox.len(),
        }
    }

    fn put_back(&mut self, level: Level) {
        self.copies = level.copies;
        self.wakes = level.wakes;
        self.listening = level.listening;
        self.outbox.truncate(level.sent);
    }
}

fn err(e: wasmtime::Error) -> String {
    format!("{e:?}")
}

/// The component on wasmtime, a pool of instances over the host's copies.
pub struct ComponentTier {
    engine: Engine,
    component: Component,
    store: Store<Host>,
}

impl ComponentTier {
    /// Component `component` of mod `mod_id`, whose call table is `table`, on
    /// `nodes`.
    pub fn new(
        component: &[u8],
        mod_id: &str,
        table: CallTable,
        nodes: Vec<(u64, BTreeSet<String>)>,
    ) -> Result<Self, String> {
        let engine = Engine::new(&Config::new()).map_err(err)?;
        let sites = SiteTable::of(component);
        let component = Component::new(&engine, component).map_err(err)?;
        let mut router = Router::by_handle();
        router.register(mod_id, &BTreeMap::new(), table)?;
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites,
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
        let store = Self::instantiate(&engine, &component, host)?;
        Ok(ComponentTier {
            engine,
            component,
            store,
        })
    }

    /// The pool's instances, in a fresh store holding `host`.
    fn instantiate(
        engine: &Engine,
        component: &Component,
        host: Host,
    ) -> Result<Store<Host>, String> {
        let mut st = Store::new(engine, host);
        let linker = linker(engine).map_err(err)?;
        for _ in 0..POOL {
            let instance = linker.instantiate(&mut st, component).map_err(err)?;
            let exports = Exports {
                run: instance.get_typed_func(&mut st, "run").map_err(err)?,
                resume: instance.get_typed_func(&mut st, "resume").map_err(err)?,
                deliver: instance.get_typed_func(&mut st, "deliver").ok(),
                serve: instance.get_typed_func(&mut st, "serve").ok(),
            };
            st.data_mut().pool.push(exports);
        }
        Ok(st)
    }

    /// A run about node `node` on the pool's first instance, then what it sent
    /// handed on, each delivery a run of its own.
    fn in_run<T>(
        &mut self,
        node: u64,
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<T>,
    ) -> Result<T, Stop> {
        let v = self.one_run(node, f)?;
        self.hand_on()?;
        Ok(v)
    }

    /// What the runs sent past their nodes handed on, in order.
    fn hand_on(&mut self) -> Result<(), Stop> {
        while let Some(sent) = self.store.data_mut().outbox.take_next() {
            let Sent::Answer { key, payload } = sent else {
                continue;
            };
            let to: Vec<u64> = (self.store.data().listening.iter())
                .filter(|(_, keys)| keys.contains(&key))
                .map(|(h, _)| *h)
                .collect();
            for h in to {
                let payload = payload.clone();
                self.one_run(h, |st, e| {
                    let deliver = e
                        .deliver
                        .ok_or_else(|| wasmtime::Error::msg("no `deliver`"))?;
                    deliver.call(st, (h, key, payload))
                })?;
            }
        }
        Ok(())
    }

    fn one_run<T>(
        &mut self,
        node: u64,
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<T>,
    ) -> Result<T, Stop> {
        let h = self.store.data_mut();
        h.router.clear();
        h.router.enter(0, node).map_err(Stop::Broken)?;
        let before = h.level();
        h.levels.clear();
        let e = h.pool[0];
        let r = f(&mut self.store, e);
        let h = self.store.data_mut();
        h.router.clear();
        h.levels.clear();
        if r.is_err() {
            // An instance a trap went through can't be entered again (the component
            // model's rule), and a plan ends at a fault.
            h.put_back(before);
        }
        r.map_err(|_| Stop::Fault)
    }
}

impl NodeTier for ComponentTier {
    fn set_now(&mut self, beat: i64) {
        self.store.data_mut().now = beat;
    }

    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop> {
        let entry = entry.to_string();
        self.in_run(node, |st, e| e.run.call(st, (entry, node)).map(|(v,)| v))
    }

    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop> {
        self.in_run(node, |st, e| e.resume.call(st, (node, now)))
    }

    fn wake(&self, node: u64) -> i64 {
        self.store.data().wakes.get(&node).copied().unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        let old = self.store.data();
        let host = Host {
            lines: old.lines.clone(),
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
        self.store = Self::instantiate(&self.engine, &self.component, host)?;
        Ok(())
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

/// `mods.call`: routed back to the mod, served in the pool's instance for its depth.
fn call(
    mut s: Cx<'_>,
    (unit, function, handle, args): (u64, u64, u64, Vec<u8>),
) -> wasmtime::Result<(Answer,)> {
    let h = s.data_mut();
    let target = h
        .router
        .route(unit, function)
        .map_err(wasmtime::Error::msg)?;
    h.router
        .enter(target, handle)
        .map_err(wasmtime::Error::msg)?;
    let depth = h.router.depth();
    let e = *h
        .pool
        .get(depth - 1)
        .ok_or_else(|| wasmtime::Error::msg(format!("calls nest deeper than {POOL}")))?;
    let serve = e
        .serve
        .ok_or_else(|| wasmtime::Error::msg("the mod serves no calls"))?;
    let (answer,) = serve.call(&mut s, (unit, function, handle, args))?;
    s.data_mut().router.leave();
    Ok((answer,))
}

/// The net host's imports, answered from the store's [`Host`].
fn linker(engine: &Engine) -> wasmtime::Result<Linker<Host>> {
    let mut linker = Linker::<Host>::new(engine);
    linker.instance("net:host/log@0.1.0")?.func_wrap(
        "line",
        |mut s: Cx<'_>, (msg,): (String,)| {
            s.data_mut().lines.push(msg);
            Ok(())
        },
    )?;
    linker.instance("net:host/log@0.1.0")?.func_wrap(
        "fault",
        |mut s: Cx<'_>, (site, why): (Option<u32>, String)| {
            let h = s.data_mut();
            h.fault = Some(h.sites.say(site, &why));
            Ok(())
        },
    )?;
    linker
        .instance("net:host/clock@0.1.0")?
        .func_wrap("now", |s: Cx<'_>, (): ()| Ok((s.data().now,)))?;
    linker
        .instance("net:host/node@0.1.0")?
        .func_wrap("glow", |_: Cx<'_>, (_node, _to): (u64, f64)| Ok(()))?;
    linker
        .instance("net:host/batch@0.1.0")?
        .func_wrap("mint", |_: Cx<'_>, (count, _reason): (i64, String)| {
            Ok((count,))
        })?;
    let mut instances = linker.instance("net:host/instances@0.1.0")?;
    instances.func_wrap("load", |s: Cx<'_>, (unit, handle): (String, u64)| {
        let h = s.data();
        let carries = (h.nodes.iter()).any(|(n, us)| *n == handle && us.contains(&unit));
        let copy = h.copies.get(&(unit, handle)).cloned().unwrap_or_default();
        Ok((carries.then_some(copy),))
    })?;
    instances.func_wrap(
        "save",
        |mut s: Cx<'_>, (unit, handle, state): (String, u64, Vec<u8>)| {
            s.data_mut().copies.insert((unit, handle), state);
            Ok(())
        },
    )?;
    let mut tasks = linker.instance("net:host/tasks@0.1.0")?;
    tasks.func_wrap("wake", |mut s: Cx<'_>, (handle, at): (u64, i64)| {
        s.data_mut().wakes.insert(handle, at);
        Ok(())
    })?;
    tasks.func_wrap("send", |mut s: Cx<'_>, (key, payload): (u64, Vec<u8>)| {
        s.data_mut().outbox.send(Sent::Answer { key, payload });
        Ok(())
    })?;
    tasks.func_wrap(
        "listen",
        |mut s: Cx<'_>, (handle, keys): (u64, Vec<u64>)| {
            s.data_mut().listening.insert(handle, keys);
            Ok(())
        },
    )?;
    linker
        .instance("net:host/find@0.1.0")?
        .func_wrap("all", |s: Cx<'_>, (unit,): (String,)| {
            let handles: Vec<u64> = (s.data().nodes.iter())
                .filter(|(_, us)| us.contains(&unit))
                .map(|(h, _)| *h)
                .collect();
            Ok((handles,))
        })?;
    let mut mods = linker.instance("net:host/mods@0.1.0")?;
    mods.func_wrap("call", call)?;
    mods.func_wrap("loaded", |s: Cx<'_>, (name,): (String,)| {
        Ok((s.data().router.loaded(&name),))
    })?;
    mods.func_wrap(
        "raise",
        |_: Cx<'_>, (_event, _handle, _payload): (u64, u64, Vec<u8>)| Ok(()),
    )?;
    let mut t = linker.instance("net:host/transactions@0.1.0")?;
    t.func_wrap("begin", |mut s: Cx<'_>, (): ()| {
        let h = s.data_mut();
        let level = h.level();
        h.levels.push(level);
        Ok(())
    })?;
    t.func_wrap("end", |mut s: Cx<'_>, (keep,): (bool,)| {
        let h = s.data_mut();
        if let Some(level) = h.levels.pop()
            && !keep
        {
            h.put_back(level);
        }
        Ok((keep,))
    })?;
    Ok(linker)
}
