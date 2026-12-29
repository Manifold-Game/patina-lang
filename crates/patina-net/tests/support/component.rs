//! The third runner: the built components on wasmtime, their imports answered
//! through the component model from the net host's WIT. Where the core modules on
//! wasmi agree with the interpreter and this doesn't, the component's glue is wrong.
//!
//! As on wasmi ([`patina_net::run::wasm`]), the host keeps each part's copy on each
//! node as bytes, what a component asks of the host is the mod's whose run is
//! innermost, and each mod's instances are a pool, one for each depth of calls in
//! progress: a component instance is never entered again while it runs.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use patina_link::generic::calls::Router;
use patina_link::generic::sites::SiteTable;
use patina_net::run::build::Program;
use patina_net::run::{NodeTier, Stop, entry_of};
use patina_toy::run::outbox::{Outbox, Sent};
use wasmtime::component::{Component, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store, StoreContextMut};

/// How many calls may be in progress one inside another.
const POOL: usize = patina_net::run::wasm::POOL;

type Answer = Result<Vec<u8>, Vec<u8>>;
type Cx<'a> = StoreContextMut<'a, Host>;
/// `deliver(handle, key, payload)`: an answer a paused call listens for.
type Deliver = TypedFunc<(u64, u64, Vec<u8>), ()>;
/// `hear(event, handle, payload)`: another mod's event.
type Hear = TypedFunc<(u64, u64, Vec<u8>), ()>;
/// `serve(unit, function, handle, args)`: a call routed to the mod, answered.
type Serve = TypedFunc<(u64, u64, u64, Vec<u8>), (Answer,)>;

/// One instance's exports.
#[derive(Clone, Copy)]
struct Exports {
    run: TypedFunc<(String, u64), (i64,)>,
    resume: TypedFunc<(u64, i64), ()>,
    deliver: Option<Deliver>,
    hear: Option<Hear>,
    upgrade: Option<TypedFunc<(u64,), ()>>,
    serve: Option<Serve>,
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
pub struct Host {
    lines: Vec<String>,
    /// What a component said through `log.fault` before it trapped: its site's
    /// place, then its reason.
    fault: Option<String>,
    /// Each mod's site table, which a fault's site is read in.
    sites: Vec<SiteTable>,
    now: i64,
    nodes: Vec<(u64, BTreeSet<String>)>,
    copies: BTreeMap<CopyKey, Vec<u8>>,
    wakes: BTreeMap<(usize, u64), i64>,
    listening: BTreeMap<(usize, u64), Vec<u64>>,
    router: Router,
    pools: Vec<Vec<Exports>>,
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

    /// The mod whose run is innermost.
    fn calling(&self) -> usize {
        self.router.innermost().map_or(0, |(m, _)| m)
    }
}

fn err(e: wasmtime::Error) -> String {
    format!("{e:?}")
}

/// The components on wasmtime, a pool of instances of each over the host's copies.
pub struct ComponentTier {
    engine: Engine,
    linker: Linker<Host>,
    ids: Vec<String>,
    components: Vec<Component>,
    store: Store<Host>,
    /// The first mod's later builds, each with the router its table gives.
    releases: VecDeque<(Vec<u8>, Router)>,
}

impl ComponentTier {
    /// `program`'s mods at their first builds, on the program's nodes.
    pub fn new(program: &Program) -> Result<Self, String> {
        let engine = Engine::new(&Config::new()).map_err(err)?;
        let linker = linker(&engine).map_err(err)?;
        let firsts: Vec<&[u8]> = (program.mods.iter())
            .map(|m| m.versions[0].linked.component.as_slice())
            .collect();
        let components = (firsts.iter())
            .map(|c| Component::new(&engine, c).map_err(err))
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
        for c in &components {
            let pool = pool(&linker, c, &mut store)?;
            store.data_mut().pools.push(pool);
        }
        let first = &program.mods[0];
        let releases = (1..first.versions.len())
            .map(|v| {
                Ok((
                    first.versions[v].linked.component.clone(),
                    program.router(v)?,
                ))
            })
            .collect::<Result<_, String>>()?;
        Ok(ComponentTier {
            engine,
            linker,
            ids: program.mods.iter().map(|m| m.id.clone()).collect(),
            components,
            store,
            releases,
        })
    }

    /// A run of mod `m` about node `node` on its pool's first instance, then what
    /// it sent handed on, each delivery a run of its own.
    fn in_run<T>(
        &mut self,
        at: (usize, u64),
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<T>,
    ) -> Result<T, Stop> {
        let v = self.one_run(at, f)?;
        self.hand_on()?;
        Ok(v)
    }

    /// What the runs sent past their nodes and mods handed on, in order.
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
                        let payload = payload.clone();
                        self.deliver((to.module, handle), &to.by, |st, e| {
                            let hear = e.hear.ok_or_else(|| wasmtime::Error::msg("no `hear`"))?;
                            hear.call(st, (to.handler, handle, payload))
                        })?;
                    }
                }
                Sent::Answer { key, payload } => {
                    let to: Vec<(usize, u64)> = (self.store.data().listening.iter())
                        .filter(|(_, keys)| keys.contains(&key))
                        .map(|(at, _)| *at)
                        .collect();
                    for (m, h) in to {
                        let payload = payload.clone();
                        self.deliver((m, h), "a waiting call's answer", |st, e| {
                            let deliver = e
                                .deliver
                                .ok_or_else(|| wasmtime::Error::msg("no `deliver`"))?;
                            deliver.call(st, (h, key, payload))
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
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<()>,
    ) -> Result<(), Stop> {
        let r = self.one_run(at, f);
        if r != Err(Stop::Fault) {
            return r;
        }
        let h = self.store.data_mut();
        let why = h.fault.take();
        h.outbox.faulted(by, why);
        // A trap leaves the store's instances unenterable (the component model's
        // rule): the host makes fresh ones over the copies put back.
        let outbox = std::mem::take(&mut h.outbox);
        self.reload().map_err(Stop::Broken)?;
        self.store.data_mut().outbox = outbox;
        Ok(())
    }

    fn one_run<T>(
        &mut self,
        (m, node): (usize, u64),
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<T>,
    ) -> Result<T, Stop> {
        let h = self.store.data_mut();
        h.router.clear();
        h.router.enter(m, node).map_err(Stop::Broken)?;
        let (before, printed) = (h.level(), h.lines.len());
        h.levels.clear();
        let e = h.pools[m][0];
        let r = f(&mut self.store, e);
        let h = self.store.data_mut();
        // What the host refused, when the module said nothing.
        if let Err(e) = &r
            && h.fault.is_none()
            && e.downcast_ref::<wasmtime::Trap>().is_none()
        {
            h.fault = Some(e.root_cause().to_string());
        }
        h.router.clear();
        h.levels.clear();
        if r.is_err() {
            // An instance a trap went through can't be entered again (the component
            // model's rule), and a plan ends at a fault.
            h.put_back(before);
            patina_toy::run::mark_undone(&mut h.lines[printed..]);
        }
        r.map_err(|_| Stop::Fault)
    }

    /// The first mod's next build taken up, then every node's copies upgraded: the
    /// node whose upgrade trapped, if one did.
    fn take_up(&mut self, bytes: &[u8], router: Router) -> Result<(), (u64, Stop)> {
        let broken = |e: String| (0, Stop::Broken(e));
        let component = Component::new(&self.engine, bytes).map_err(|e| broken(err(e)))?;
        let pool = pool(&self.linker, &component, &mut self.store).map_err(broken)?;
        let h = self.store.data_mut();
        h.pools[0] = pool;
        h.sites[0] = SiteTable::of(bytes);
        h.router = router;
        self.components[0] = component;
        let nodes: Vec<u64> = self.store.data().nodes.iter().map(|(n, _)| *n).collect();
        for node in nodes {
            self.one_run((0, node), |st, e| {
                let upgrade = e
                    .upgrade
                    .ok_or_else(|| wasmtime::Error::msg("no `upgrade`"))?;
                upgrade.call(st, (node,))
            })
            .map_err(|stop| (node, stop))?;
        }
        Ok(())
    }
}

/// A pool of `component`'s instances in `st`.
fn pool(
    linker: &Linker<Host>,
    component: &Component,
    st: &mut Store<Host>,
) -> Result<Vec<Exports>, String> {
    let mut pool = Vec::new();
    for _ in 0..POOL {
        let instance = linker.instantiate(&mut *st, component).map_err(err)?;
        pool.push(Exports {
            run: instance.get_typed_func(&mut *st, "run").map_err(err)?,
            resume: instance.get_typed_func(&mut *st, "resume").map_err(err)?,
            deliver: instance.get_typed_func(&mut *st, "deliver").ok(),
            hear: instance.get_typed_func(&mut *st, "hear").ok(),
            upgrade: instance.get_typed_func(&mut *st, "upgrade").ok(),
            serve: instance.get_typed_func(&mut *st, "serve").ok(),
        });
    }
    Ok(pool)
}

impl NodeTier for ComponentTier {
    fn set_now(&mut self, beat: i64) {
        self.store.data_mut().now = beat;
    }

    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop> {
        let ids: Vec<&str> = self.ids.iter().map(String::as_str).collect();
        let (m, body) = entry_of(&ids, entry).map_err(Stop::Broken)?;
        let body = body.to_string();
        self.in_run((m, node), |st, e| {
            e.run.call(st, (body, node)).map(|(v,)| v)
        })
    }

    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop> {
        for m in 0..self.ids.len() {
            let wake = self.store.data().wakes.get(&(m, node)).copied();
            if (0..=now).contains(&wake.unwrap_or(-1)) {
                self.in_run((m, node), |st, e| e.resume.call(st, (node, now)))?;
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
            lines: old.lines.clone(),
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
        for c in &self.components {
            let pool = pool(&self.linker, c, &mut self.store)?;
            self.store.data_mut().pools.push(pool);
        }
        Ok(())
    }

    fn release(&mut self) -> Result<(), (u64, Stop)> {
        let Some((bytes, router)) = self.releases.pop_front() else {
            return Err((0, Stop::Broken("a release with no next version".into())));
        };
        let h = self.store.data();
        let kept = (
            h.level(),
            h.pools[0].clone(),
            h.sites[0].clone(),
            h.router.clone(),
        );
        let component = self.components[0].clone();
        let r = self.take_up(&bytes, router);
        if r.is_err() {
            let (level, pool, sites, router) = kept;
            let h = self.store.data_mut();
            h.put_back(level);
            (h.pools[0], h.sites[0], h.router) = (pool, sites, router);
            self.components[0] = component;
            // A trap leaves the store's instances unenterable (the component model's
            // rule): the host makes fresh ones over the copies put back.
            let fault = self.store.data_mut().fault.take();
            self.reload().map_err(|e| (0, Stop::Broken(e)))?;
            self.store.data_mut().fault = fault;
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

/// `mods.call`: routed to the mod that serves it, served in its pool's instance for
/// the call's depth.
fn call(
    mut s: Cx<'_>,
    (unit, function, handle, args): (u64, u64, u64, Vec<u8>),
) -> wasmtime::Result<(Answer,)> {
    let h = s.data_mut();
    let routed = h
        .router
        .route(unit, function, handle)
        .map_err(wasmtime::Error::msg)?;
    // A default of the caller's own: it runs it itself.
    if routed.not_served {
        return Ok((Err(Vec::new()),));
    }
    let args = routed.args(&args);
    let (unit, function, target) = (routed.unit, routed.function, routed.module);
    h.router
        .enter(target, handle)
        .map_err(wasmtime::Error::msg)?;
    let depth = h.router.depth();
    let e = *(h.pools.get(target))
        .and_then(|pool| pool.get(depth - 1))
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
            let said = h
                .sites
                .get(h.calling())
                .map_or(why.clone(), |s| s.say(site, &why));
            h.fault = Some(h.router.said_by(h.calling(), said));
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
        let key = (h.calling(), unit, handle);
        let copy = h.copies.get(&key).cloned().unwrap_or_default();
        Ok((carries.then_some(copy),))
    })?;
    instances.func_wrap(
        "save",
        |mut s: Cx<'_>, (unit, handle, state): (String, u64, Vec<u8>)| {
            let h = s.data_mut();
            h.copies.insert((h.calling(), unit, handle), state);
            Ok(())
        },
    )?;
    let mut tasks = linker.instance("net:host/tasks@0.1.0")?;
    tasks.func_wrap("wake", |mut s: Cx<'_>, (handle, at): (u64, i64)| {
        let h = s.data_mut();
        h.wakes.insert((h.calling(), handle), at);
        Ok(())
    })?;
    tasks.func_wrap("send", |mut s: Cx<'_>, (key, payload): (u64, Vec<u8>)| {
        s.data_mut().outbox.send(Sent::Answer { key, payload });
        Ok(())
    })?;
    tasks.func_wrap(
        "listen",
        |mut s: Cx<'_>, (handle, keys): (u64, Vec<u64>)| {
            let h = s.data_mut();
            h.listening.insert((h.calling(), handle), keys);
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
        |mut s: Cx<'_>, (event, handle, payload): (u64, u64, Vec<u8>)| {
            let h = s.data_mut();
            let from = h.calling();
            h.outbox.send(Sent::Raised {
                from,
                event,
                handle,
                payload,
            });
            Ok(())
        },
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
