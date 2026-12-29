//! The third runner: the built components on wasmtime, their imports answered
//! through the component model from the toy's WIT. Where the core modules on wasmi
//! agree with the interpreter and this doesn't, the components' glue is wrong.
//!
//! Several mods run in one store, one instance each: `mods.call` is routed by the
//! [`Router`] to the instance that serves it, whose `serve` export runs inside.
//! What a run raises for other mods (`mods.raise`), and the answers it sends to
//! paused calls (`tasks.send`), wait in the toy's [`Outbox`] until the outermost run
//! ends, then go to each hearer's `hear` export, and each listener's `deliver`.
//! A call is part of the caller's transaction: the callee's state is kept
//! (`save-state`) before the first call into it within the innermost one, and put
//! back (`load-state`) when that is undone ([`Entered`]).

use std::collections::BTreeMap;

use patina_link::generic::calls::{CallTable, Routed, Router};
use patina_link::generic::sites::SiteTable;
use patina_toy::run::entered::{Entered, Undo};
use patina_toy::run::ledger::Ledger;
use patina_toy::run::outbox::{Outbox, Sent};
use patina_toy::run::stage::{self, Dice};
use patina_toy::run::store as toy_store;
use patina_toy::run::{Stop, Tier};
use wasmtime::component::{Component, Linker, TypedFunc};
use wasmtime::{AsContextMut, Config, Engine, Store, StoreContextMut};

type Answer = Result<Vec<u8>, Vec<u8>>;
/// A mod's `serve` export: another mod's call of its function, answered.
type Serve = TypedFunc<(u64, u64, u64, Vec<u8>), (Answer,)>;

/// One mod's exports.
#[derive(Clone, Copy)]
struct Exports {
    run: TypedFunc<(String,), (i64,)>,
    resume: TypedFunc<(i64,), ()>,
    fire: TypedFunc<(String, Vec<u8>), ()>,
    hear: TypedFunc<(u64, u64, Vec<u8>), ()>,
    deliver: TypedFunc<(u64, Vec<u8>), ()>,
    serve: Option<Serve>,
    save_state: TypedFunc<(), (Vec<u8>,)>,
    load_state: TypedFunc<(Vec<u8>,), ()>,
}

/// What the toy's imports read and write.
pub struct Host {
    lines: Vec<String>,
    /// What a component said through `console.fault` before it trapped: its site's
    /// place in its mod's site table, then its reason.
    fault: Option<String>,
    /// Each mod's site table, which a fault's site is read in.
    sites: Vec<SiteTable>,
    store: toy_store::Store,
    now: i64,
    wakes: Vec<i64>,
    router: Router,
    mods: Vec<Exports>,
    /// Each mod's component, and its spare instances: each runs a struct's function
    /// while the mod is running (`Router::enter_routed`).
    components: Vec<Component>,
    spares: Vec<Vec<Exports>>,
    /// The toy's seeded draw (`random.draw`).
    dice: Dice,
    /// The toy's ledger, and what each mod's cells are named by in it.
    ledger: Ledger,
    prefixes: Vec<String>,
    /// What the runs sent past their mods, until the outermost run ends.
    outbox: Outbox,
    /// The keys each mod's paused calls wait for an answer on (`tasks.listen`).
    listening: Vec<Vec<u64>>,
    /// Each mod a call entered in an open transaction, as it was.
    entered: Entered<Vec<u8>>,
}

/// What an undone transaction changed put back: the outbox cut back, the store,
/// then each mod it entered, by its `load-state`.
fn put_back(mut s: StoreContextMut<'_, Host>, undo: Undo<Vec<u8>>) -> wasmtime::Result<()> {
    let h = s.data_mut();
    h.outbox.truncate(undo.sent);
    if let Some(store) = undo.store {
        h.store = store;
    }
    for (m, state) in undo.mods {
        let e = s.data().mods[m];
        e.load_state.call(&mut s, (state,))?;
    }
    Ok(())
}

/// The components, instantiated.
pub struct ComponentTier {
    engine: Engine,
    components: Vec<Component>,
    /// Each mod's id; one mod alone is named by nothing.
    ids: Vec<String>,
    /// The program's later versions, compiled, with their site tables and call
    /// tables, in order: what each swap takes up.
    next: Vec<(Component, SiteTable, CallTable)>,
    store: Store<Host>,
}

fn err(e: wasmtime::Error) -> String {
    format!("{e:?}")
}

/// The call table component `c` carries: what a mod alone is registered with.
fn table_of(c: &[u8]) -> Result<CallTable, String> {
    Ok(CallTable::from_component(c)?.unwrap_or_default())
}

impl ComponentTier {
    /// A mod alone, registered with the router by the call table its component
    /// carries, as any mod is: `mods.things` lists its own units.
    pub fn new(component: &[u8], store: toy_store::Store) -> Result<Self, String> {
        let router = Router::alone("", table_of(component)?)?;
        Self::together(&[(String::new(), component.to_vec())], router, store)
    }

    /// Several mods' components (each with its id) in one store, their calls routed
    /// by `router`, where each is registered in this order.
    pub fn together(
        mods: &[(String, Vec<u8>)],
        router: Router,
        store: toy_store::Store,
    ) -> Result<Self, String> {
        let engine = Engine::new(&Config::new()).map_err(err)?;
        let components = mods
            .iter()
            .map(|(_, c)| Component::new(&engine, c).map_err(err))
            .collect::<Result<Vec<_>, _>>()?;
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites: mods.iter().map(|(_, c)| SiteTable::of(c)).collect(),
            store,
            now: 0,
            wakes: vec![-1; mods.len()],
            router,
            mods: Vec::new(),
            components: Vec::new(),
            spares: Vec::new(),
            dice: Dice::default(),
            ledger: Ledger::default(),
            prefixes: mods.iter().map(|(id, _)| id.clone()).collect(),
            outbox: Outbox::default(),
            listening: vec![Vec::new(); mods.len()],
            entered: Entered::default(),
        };
        Ok(ComponentTier {
            store: Self::instantiate(&engine, &components, host)?,
            engine,
            components,
            ids: mods.iter().map(|(id, _)| id.clone()).collect(),
            next: Vec::new(),
        })
    }

    /// The first of `components` (a program's versions) instantiated with the store
    /// as `store` holds it; each swap takes up the next.
    pub fn versions(components: &[Vec<u8>], store: toy_store::Store) -> Result<Self, String> {
        let (first, rest) = components.split_first().ok_or("a program of no versions")?;
        let mut tier = Self::new(first, store)?;
        tier.next = rest
            .iter()
            .map(|c| {
                Ok((
                    Component::new(&tier.engine, c).map_err(err)?,
                    SiteTable::of(c),
                    table_of(c)?,
                ))
            })
            .collect::<Result<_, String>>()?;
        Ok(tier)
    }

    /// Each of `components` instantiated in a fresh store holding `host`.
    fn instantiate(
        engine: &Engine,
        components: &[Component],
        host: Host,
    ) -> Result<Store<Host>, String> {
        let mut st = Store::new(engine, host);
        for (i, component) in components.iter().enumerate() {
            let exports = Self::instance_of(engine, component, i, &mut st)?;
            let h = st.data_mut();
            h.mods.push(exports);
            h.components.push(component.clone());
            h.spares.push(Vec::new());
        }
        Ok(st)
    }

    /// An instance of mod `i`'s `component` in the store `st`.
    fn instance_of(
        engine: &Engine,
        component: &Component,
        i: usize,
        mut st: impl AsContextMut<Data = Host>,
    ) -> Result<Exports, String> {
        let instance = Self::linker(engine, i)?
            .instantiate(&mut st, component)
            .map_err(err)?;
        Ok(Exports {
            run: instance.get_typed_func(&mut st, "run").map_err(err)?,
            resume: instance.get_typed_func(&mut st, "resume").map_err(err)?,
            fire: instance.get_typed_func(&mut st, "fire").map_err(err)?,
            hear: instance.get_typed_func(&mut st, "hear").map_err(err)?,
            deliver: instance.get_typed_func(&mut st, "deliver").map_err(err)?,
            serve: instance.get_typed_func(&mut st, "serve").ok(),
            save_state: instance
                .get_typed_func(&mut st, "save-state")
                .map_err(err)?,
            load_state: instance
                .get_typed_func(&mut st, "load-state")
                .map_err(err)?,
        })
    }

    /// Every mod's state saved, `components` instantiated afresh, and the states
    /// loaded there.
    fn take_over(
        &mut self,
        components: Vec<Component>,
        sites: Vec<SiteTable>,
        carry: bool,
    ) -> Result<(), String> {
        let states = match carry {
            true => self.states()?,
            false => Vec::new(),
        };
        self.start_over(components, sites, states)
    }

    /// Every mod's state ([`ComponentTier::save_state`]).
    fn states(&mut self) -> Result<Vec<Vec<u8>>, String> {
        (0..self.components.len())
            .map(|m| self.save_state(m))
            .collect()
    }

    /// `components` instantiated afresh in a new store, each given its state of
    /// `states`, if any.
    fn start_over(
        &mut self,
        components: Vec<Component>,
        sites: Vec<SiteTable>,
        states: Vec<Vec<u8>>,
    ) -> Result<(), String> {
        let old = self.store.data();
        let host = Host {
            lines: Vec::new(),
            fault: None,
            sites,
            store: old.store.clone(),
            now: old.now,
            wakes: vec![-1; components.len()],
            router: old.router.clone(),
            mods: Vec::new(),
            components: Vec::new(),
            spares: Vec::new(),
            dice: old.dice.clone(),
            ledger: old.ledger.clone(),
            prefixes: old.prefixes.clone(),
            outbox: Outbox::default(),
            listening: vec![Vec::new(); components.len()],
            entered: Entered::default(),
        };
        self.store = Self::instantiate(&self.engine, &components, host)?;
        self.components = components;
        for (m, state) in states.into_iter().enumerate() {
            let e = self.store.data().mods[m];
            e.load_state.call(&mut self.store, (state,)).map_err(err)?;
        }
        Ok(())
    }

    /// Mod `m`'s state, as its `save-state` gives it: what a reload carries over, and
    /// what a test reads a unit's vars back from (the fuzzer's fifth path).
    pub fn save_state(&mut self, m: usize) -> Result<Vec<u8>, String> {
        let e = self.store.data().mods[m];
        let (state,) = e.save_state.call(&mut self.store, ()).map_err(err)?;
        Ok(state)
    }

    /// The toy's transactions' and ledger's imports for mod `i`, answered from the
    /// store's [`Host`].
    fn link_ledger(linker: &mut Linker<Host>, i: usize) -> wasmtime::Result<()> {
        type Cx<'a> = StoreContextMut<'a, Host>;
        // What the ledger refuses traps the run, saying why.
        fn answered<T>(
            s: &mut Cx<'_>,
            r: Result<T, patina_toy::run::ledger::Refused>,
        ) -> wasmtime::Result<T> {
            r.map_err(|e| {
                s.data_mut().fault = Some(e.to_string());
                wasmtime::Error::msg(e.to_string())
            })
        }
        let mut t = linker.instance("toy:host/transactions@0.1.0")?;
        t.func_wrap("begin", |mut s: Cx<'_>, (): ()| {
            let h = s.data_mut();
            h.ledger.begin();
            h.entered.begin(h.outbox.len());
            Ok(())
        })?;
        t.func_wrap("end", |mut s: Cx<'_>, (keep,): (bool,)| {
            let kept = s.data_mut().ledger.end(keep);
            if let Some(undo) = s.data_mut().entered.end(keep && kept) {
                put_back(s.as_context_mut(), undo)?;
            }
            Ok((kept,))
        })?;
        let mut l = linker.instance("toy:host/ledger@0.1.0")?;
        l.func_wrap(
            "mint",
            |mut s: Cx<'_>, (_kind, count, _reason): (String, i64, String)| {
                Ok((s.data_mut().ledger.mint(count),))
            },
        )?;
        let cell = move |s: &Cx<'_>, cell: &str| Ledger::cell(&s.data().prefixes[i], cell);
        l.func_wrap(
            "take",
            move |mut s: Cx<'_>, (_handle, c, count): (u64, String, i64)| {
                let key = cell(&s, &c);
                Ok((s.data_mut().ledger.take(&key, count),))
            },
        )?;
        l.func_wrap(
            "put",
            move |mut s: Cx<'_>, (_handle, c, held): (u64, String, u32)| {
                let key = cell(&s, &c);
                let r = s.data_mut().ledger.put(&key, held);
                answered(&mut s, r)
            },
        )?;
        l.func_wrap("value", move |s: Cx<'_>, (_handle, c): (u64, String)| {
            Ok((s.data().ledger.value(&cell(&s, &c)),))
        })?;
        l.func_wrap("split", move |mut s: Cx<'_>, (held, count): (u32, i64)| {
            let r = s.data_mut().ledger.split(held, count);
            Ok((answered(&mut s, r)?,))
        })?;
        l.func_wrap("merge", move |mut s: Cx<'_>, (into, other): (u32, u32)| {
            let r = s.data_mut().ledger.merge(into, other);
            answered(&mut s, r)
        })?;
        l.func_wrap(
            "burn",
            move |mut s: Cx<'_>, (held, _reason): (u32, String)| {
                let r = s.data_mut().ledger.burn(held);
                answered(&mut s, r)
            },
        )?;
        l.func_wrap("held-value", move |mut s: Cx<'_>, (held,): (u32,)| {
            let r = s.data().ledger.held_value(held);
            Ok((answered(&mut s, r)?,))
        })?;
        Ok(())
    }

    /// The toy's imports for mod `i`, answered from the store's [`Host`].
    fn linker(engine: &Engine, i: usize) -> Result<Linker<Host>, String> {
        let mut linker = Linker::<Host>::new(engine);
        Self::link_ledger(&mut linker, i).map_err(err)?;
        let mut console = linker.instance("toy:host/console@0.1.0").map_err(err)?;
        console
            .func_wrap(
                "print",
                |mut s: StoreContextMut<'_, Host>, (msg,): (String,)| {
                    s.data_mut().lines.push(msg);
                    Ok(())
                },
            )
            .map_err(err)?;
        console
            .func_wrap(
                "fault",
                |mut s: StoreContextMut<'_, Host>, (site, why): (Option<u32>, String)| {
                    let h = s.data_mut();
                    let m = h.router.innermost().map_or(0, |(m, _)| m);
                    let said = h.sites.get(m).map_or(why.clone(), |t| t.say(site, &why));
                    h.fault = Some(h.router.said_by(m, said));
                    Ok(())
                },
            )
            .map_err(err)?;
        let mut kept = linker.instance("toy:host/store@0.1.0").map_err(err)?;
        kept.func_wrap("get", |s: StoreContextMut<'_, Host>, (key,): (String,)| {
            Ok((toy_store::get(&s.data().store, &key),))
        })
        .map_err(err)?;
        kept.func_wrap(
            "set",
            |mut s: StoreContextMut<'_, Host>, (key, value): (String, i64)| {
                toy_store::set(&mut s.data_mut().store, &key, value);
                Ok(())
            },
        )
        .map_err(err)?;
        // A `saved` var's key is its mod's own, as a ledger's cell is.
        kept.func_wrap(
            "load",
            move |s: StoreContextMut<'_, Host>, (key,): (String,)| {
                let key = Ledger::cell(&s.data().prefixes[i], &key);
                Ok((toy_store::load(&s.data().store, &key),))
            },
        )
        .map_err(err)?;
        kept.func_wrap(
            "save",
            move |mut s: StoreContextMut<'_, Host>, (key, value): (String, Vec<u8>)| {
                let key = Ledger::cell(&s.data().prefixes[i], &key);
                toy_store::save(&mut s.data_mut().store, &key, value);
                Ok(())
            },
        )
        .map_err(err)?;
        kept.func_wrap(
            "spend",
            |mut s: StoreContextMut<'_, Host>, (key, count): (String, i64)| {
                Ok((stage::spend(&mut s.data_mut().store, &key, count),))
            },
        )
        .map_err(err)?;
        let mut clock = linker.instance("toy:host/clock@0.1.0").map_err(err)?;
        clock
            .func_wrap("now", |s: StoreContextMut<'_, Host>, (): ()| {
                Ok((s.data().now,))
            })
            .map_err(err)?;
        let mut tasks = linker.instance("toy:host/tasks@0.1.0").map_err(err)?;
        tasks
            .func_wrap(
                "wake",
                move |mut s: StoreContextMut<'_, Host>, (at,): (i64,)| {
                    s.data_mut().wakes[i] = at;
                    Ok(())
                },
            )
            .map_err(err)?;
        tasks
            .func_wrap(
                "send",
                |mut s: StoreContextMut<'_, Host>, (key, payload): (u64, Vec<u8>)| {
                    s.data_mut().outbox.send(Sent::Answer { key, payload });
                    Ok(())
                },
            )
            .map_err(err)?;
        tasks
            .func_wrap(
                "listen",
                move |mut s: StoreContextMut<'_, Host>, (keys,): (Vec<u64>,)| {
                    s.data_mut().listening[i] = keys;
                    Ok(())
                },
            )
            .map_err(err)?;
        let mut random = linker.instance("toy:host/random@0.1.0").map_err(err)?;
        random
            .func_wrap(
                "draw",
                |mut s: StoreContextMut<'_, Host>,
                 (site, _subject, low, high): (u64, u64, i64, i64)| {
                    Ok((s.data_mut().dice.draw(site, low, high),))
                },
            )
            .map_err(err)?;
        let mut find = linker.instance("toy:host/find@0.1.0").map_err(err)?;
        find.func_wrap(
            "all",
            |_: StoreContextMut<'_, Host>, (_unit,): (String,)| Ok((stage::all(),)),
        )
        .map_err(err)?;
        find.func_wrap(
            "near",
            |_: StoreContextMut<'_, Host>,
             (_unit, x, y, z, within): (String, f64, f64, f64, f64)| {
                Ok((stage::near([x, y, z], within),))
            },
        )
        .map_err(err)?;
        let mut mods = linker.instance("toy:host/mods@0.1.0").map_err(err)?;
        mods.func_wrap(
            "call",
            |mut s: StoreContextMut<'_, Host>,
             (unit, function, handle, args): (u64, u64, u64, Vec<u8>)| {
                let routed = s
                    .data()
                    .router
                    .route(unit, function, handle)
                    .map_err(wasmtime::Error::msg)?;
                serve_routed(&mut s, &routed, handle, &args)
            },
        )
        .map_err(err)?;
        // A call through a trait value whose struct is another mod's: routed by
        // the struct's key, served about no carrier.
        mods.func_wrap(
            "call-struct",
            |mut s: StoreContextMut<'_, Host>, (key, function, args): (String, u64, Vec<u8>)| {
                let routed = s
                    .data()
                    .router
                    .route_struct(&key, function, &args)
                    .map_err(wasmtime::Error::msg)?;
                serve_routed(&mut s, &routed, 0, &args)
            },
        )
        .map_err(err)?;
        mods.func_wrap(
            "raise",
            move |mut s: StoreContextMut<'_, Host>,
                  (event, handle, payload): (u64, u64, Vec<u8>)| {
                s.data_mut().outbox.send(Sent::Raised {
                    from: i,
                    event,
                    handle,
                    payload,
                });
                Ok(())
            },
        )
        .map_err(err)?;
        mods.func_wrap(
            "loaded",
            |s: StoreContextMut<'_, Host>, (name,): (String,)| Ok((s.data().router.loaded(&name),)),
        )
        .map_err(err)?;
        mods.func_wrap(
            "things",
            |s: StoreContextMut<'_, Host>, (find, on): (u64, Option<u64>)| {
                // The toy's one carrier is handle 0.
                let offers = match on {
                    Some(h) if h != 0 => Vec::new(),
                    _ => s.data().router.offers(find),
                };
                let rows: Vec<(u64, u64)> = offers.into_iter().map(|(_, u)| (0, u)).collect();
                Ok((rows,))
            },
        )
        .map_err(err)?;
        mods.func_wrap(
            "things-near",
            |s: StoreContextMut<'_, Host>, (find, x, y, z, within): (u64, f64, f64, f64, f64)| {
                // Every carrier stands on the toy's one spot: all of them, or none.
                let offers = match stage::near([x, y, z], within).is_empty() {
                    true => Vec::new(),
                    false => s.data().router.offers(find),
                };
                let rows: Vec<(u64, u64)> = offers.into_iter().map(|(_, u)| (0, u)).collect();
                Ok((rows,))
            },
        )
        .map_err(err)?;
        Ok(linker)
    }

    /// Mod `m`'s export, called as a run of the mod's, then what the runs sent
    /// handed on, in order, each delivery a run of its own.
    fn in_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<T>,
    ) -> Result<T, Stop> {
        let v = self.one_run(m, f)?;
        while let Some(sent) = self.store.data_mut().outbox.take_next() {
            match sent {
                Sent::Raised {
                    from,
                    event,
                    handle,
                    payload,
                } => {
                    for h in self.store.data().router.hearers(from, event) {
                        let args = (h.handler, handle, payload.clone());
                        self.deliver(h.module, &h.by, |st, e| e.hear.call(st, args))?;
                    }
                }
                Sent::Answer { key, payload } => {
                    for to in 0..self.components.len() {
                        if self.store.data().listening[to].contains(&key) {
                            let args = (key, payload.clone());
                            self.deliver(to, "a waiting call's answer", |st, e| {
                                e.deliver.call(st, args)
                            })?;
                        }
                    }
                }
            }
        }
        Ok(v)
    }

    /// Something handed on to `by`, of mod `m`, as a run of its own. One that faults
    /// undoes itself alone: a trap leaves the store's instances unenterable (the
    /// component model's rule), so they are made afresh, each mod as it was before.
    fn deliver(
        &mut self,
        m: usize,
        by: &str,
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<()>,
    ) -> Result<(), Stop> {
        let states = self.states().map_err(Stop::Broken)?;
        let r = self.one_run(m, f);
        if r != Err(Stop::Fault) {
            return r;
        }
        let h = self.store.data_mut();
        let why = h.fault.take();
        h.outbox.faulted(by, why);
        let (lines, outbox) = (std::mem::take(&mut h.lines), std::mem::take(&mut h.outbox));
        let sites = h.sites.clone();
        self.start_over(self.components.clone(), sites, states)
            .map_err(Stop::Broken)?;
        let h = self.store.data_mut();
        (h.lines, h.outbox) = (lines, outbox);
        Ok(())
    }

    /// Mod `m`'s export, called as a run of the mod's: the router told it runs. A
    /// run that traps keeps nothing: its transaction undone, what it sent dropped.
    fn one_run<T>(
        &mut self,
        m: usize,
        f: impl FnOnce(&mut Store<Host>, Exports) -> wasmtime::Result<T>,
    ) -> Result<T, Stop> {
        let e = self.store.data().mods[m];
        let (printed, sent) = (
            self.store.data().lines.len(),
            self.store.data().outbox.len(),
        );
        let router = &mut self.store.data_mut().router;
        router.clear();
        router.enter(m, 0).map_err(Stop::Broken)?;
        let r = f(&mut self.store, e);
        self.store.data_mut().router.clear();
        // What the module said, else why the engine or the host stopped it.
        if let Err(e) = &r
            && self.store.data().fault.is_none()
        {
            self.store.data_mut().fault = match e.downcast_ref::<wasmtime::Trap>() {
                Some(wasmtime::Trap::StackOverflow) => Some(patina_toy::run::TOO_DEEP.to_string()),
                Some(_) => None,
                None => Some(e.root_cause().to_string()),
            };
        }
        if r.is_err() {
            // A run that trapped left its transactions open.
            self.store.data_mut().ledger.abort();
            // An instance a trap went through can't be entered again (the component
            // model's rule): the store is put back, and the mods' states are left to
            // whoever makes fresh ones ([`ComponentTier::deliver`]). A plan ends at a
            // fault of the run the toy started, showing the store after it.
            if let Some(mut undo) = self.store.data_mut().entered.abort() {
                undo.mods.clear();
                put_back(self.store.as_context_mut(), undo).map_err(|e| Stop::Broken(err(e)))?;
            }
            let h = self.store.data_mut();
            h.outbox.truncate(sent);
            patina_toy::run::mark_undone(&mut h.lines[printed..]);
        }
        r.map_err(|_| Stop::Fault)
    }

    /// The mod a body's name is of, and the name within it.
    fn entry<'e>(&self, entry: &'e str) -> Result<(usize, &'e str), Stop> {
        if self.ids.len() == 1 && self.ids[0].is_empty() {
            return Ok((0, entry));
        }
        let (m, rest) = patina_toy::mods::split_entry(entry)
            .ok_or_else(|| Stop::Broken(format!("`{entry}` names no mod")))?;
        let i = (self.ids.iter())
            .position(|id| id == m)
            .ok_or_else(|| Stop::Broken(format!("no mod `{m}` is loaded")))?;
        Ok((i, rest))
    }
}

impl Tier for ComponentTier {
    fn set_now(&mut self, tick: i64) {
        self.store.data_mut().now = tick;
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        let (m, name) = self.entry(entry)?;
        let name = name.to_string();
        self.in_run(m, |st, e| e.run.call(st, (name,)).map(|(v,)| v))
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        for m in 0..self.components.len() {
            if (0..=now).contains(&self.store.data().wakes[m]) {
                self.in_run(m, |st, e| e.resume.call(st, (now,)))?;
            }
        }
        Ok(())
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        for m in 0..self.components.len() {
            let args = (event.to_string(), payload.to_vec());
            self.in_run(m, |st, e| e.fire.call(st, args))?;
        }
        Ok(())
    }

    fn wake(&self) -> i64 {
        let wakes = &self.store.data().wakes;
        wakes
            .iter()
            .copied()
            .filter(|w| *w >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        let sites = self.store.data().sites.clone();
        self.take_over(self.components.clone(), sites, true)
    }

    fn swap(&mut self, moves: &[patina_link::carry::CellMove]) -> Result<(), String> {
        if self.next.is_empty() || self.components.len() != 1 {
            return Err("a swap with no next version".into());
        }
        let h = self.store.data_mut();
        let prefix = h.prefixes.first().cloned().unwrap_or_default();
        for m in moves {
            let cell = |c: &str| Ledger::cell(&prefix, c);
            h.ledger.rename(&cell(&m.from), &cell(&m.to));
        }
        let (next, sites, table) = self.next.remove(0);
        self.take_over(vec![next], vec![sites], true)?;
        self.store.data_mut().router = Router::alone("", table)?;
        Ok(())
    }

    fn decline(&mut self) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a swap with no next version".into());
        }
        self.next.remove(0);
        Ok(())
    }

    fn release(&mut self) -> Result<(), String> {
        if self.next.is_empty() || self.components.len() != 1 {
            return Err("a release with no next version".into());
        }
        let (next, sites, table) = self.next.remove(0);
        self.take_over(vec![next], vec![sites], false)?;
        self.store.data_mut().router = Router::alone("", table)?;
        Ok(())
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

    fn store(&self) -> toy_store::Store {
        self.store.data().store.clone()
    }

    fn ledger(&self) -> BTreeMap<String, i64> {
        self.store.data().ledger.cells()
    }
}

/// A routed call served by its mod's `serve` about `handle`, `args` the call's
/// bytes: part of the caller's transaction.
fn serve_routed(
    s: &mut StoreContextMut<'_, Host>,
    routed: &Routed,
    handle: u64,
    args: &[u8],
) -> wasmtime::Result<(Answer,)> {
    // A default of the caller's own: it runs it itself.
    if routed.not_served {
        return Ok((Err(Vec::new()),));
    }
    let args = routed.args(args);
    let (unit, function, target) = (routed.unit, routed.function, routed.module);
    let spare = s
        .data_mut()
        .router
        .enter_routed(routed, handle)
        .map_err(wasmtime::Error::msg)?;
    if spare > 0 {
        return serve_aside(s, (target, spare), (unit, function, handle, args));
    }
    let e = s.data().mods[target];
    let serve = e
        .serve
        .ok_or_else(|| wasmtime::Error::msg("the mod serves no calls"))?;
    // Part of the caller's transaction: the callee kept as it was first.
    if s.data().entered.entering(target) {
        let (state,) = e.save_state.call(&mut *s, ())?;
        let h = s.data_mut();
        h.entered.enter(target, state, &h.store);
    }
    let (answer,) = serve.call(&mut *s, (unit, function, handle, args))?;
    s.data_mut().router.leave();
    Ok((answer,))
}

/// A struct's function served by its mod's spare instance, of which nothing is kept.
fn serve_aside(
    s: &mut StoreContextMut<'_, Host>,
    (m, n): (usize, usize),
    call: (u64, u64, u64, Vec<u8>),
) -> wasmtime::Result<(Answer,)> {
    while s.data().spares[m].len() < n {
        let (engine, component) = (s.engine().clone(), s.data().components[m].clone());
        let made = ComponentTier::instance_of(&engine, &component, m, &mut *s)
            .map_err(wasmtime::Error::msg)?;
        s.data_mut().spares[m].push(made);
    }
    let serve = s.data().spares[m][n - 1]
        .serve
        .ok_or_else(|| wasmtime::Error::msg("the mod serves no calls"))?;
    let h = s.data();
    let (store, wakes, listening) = (h.store.clone(), h.wakes.clone(), h.listening.clone());
    let (answer,) = serve.call(&mut *s, call)?;
    let h = s.data_mut();
    (h.store, h.wakes, h.listening) = (store, wakes, listening);
    h.router.leave();
    Ok((answer,))
}
