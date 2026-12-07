//! The third runner: the built component on wasmtime, its imports answered through
//! the component model from the toy's WIT. Where the core module on wasmi agrees
//! with the interpreter and this doesn't, the component's glue is wrong.

use std::collections::BTreeMap;

use patina_toy::run::{Stop, Tier};
use wasmtime::component::{Component, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store, StoreContextMut};

/// What the toy's imports read and write.
pub struct Host {
    lines: Vec<String>,
    store: BTreeMap<String, i64>,
    now: i64,
    wake: i64,
}

/// A component, instantiated.
pub struct ComponentTier {
    engine: Engine,
    component: Component,
    /// The program's later versions, compiled, in order: what each swap takes up.
    next: Vec<Component>,
    store: Store<Host>,
    run: TypedFunc<(String,), (i64,)>,
    resume: TypedFunc<(i64,), ()>,
    fire: TypedFunc<(String, Vec<u8>), ()>,
    save_state: TypedFunc<(), (Vec<u8>,)>,
    load_state: TypedFunc<(Vec<u8>,), ()>,
}

impl ComponentTier {
    pub fn new(component: &[u8], store: BTreeMap<String, i64>) -> Result<Self, String> {
        let engine = Engine::new(&Config::new()).map_err(|e| e.to_string())?;
        let component = Component::new(&engine, component).map_err(|e| format!("{e:?}"))?;
        let linker = Self::linker(&engine)?;
        Self::instance(engine, component, linker, store)
    }

    /// The first of `components` (a program's versions) instantiated with the store
    /// as `store` holds it; each swap takes up the next.
    pub fn versions(components: &[Vec<u8>], store: BTreeMap<String, i64>) -> Result<Self, String> {
        let (first, rest) = components.split_first().ok_or("a program of no versions")?;
        let mut tier = Self::new(first, store)?;
        tier.next = rest
            .iter()
            .map(|c| Component::new(&tier.engine, c).map_err(|e| format!("{e:?}")))
            .collect::<Result<_, _>>()?;
        Ok(tier)
    }

    /// The state saved, `component` instantiated afresh, and the state loaded there.
    fn take_over(&mut self, component: Component) -> Result<(), String> {
        let e = |e: wasmtime::Error| format!("{e:?}");
        let (state,) = self.save_state.call(&mut self.store, ()).map_err(e)?;
        let mut fresh = Self::instance(
            self.engine.clone(),
            component,
            Self::linker(&self.engine)?,
            self.store.data().store.clone(),
        )?;
        fresh.store.data_mut().now = self.store.data().now;
        fresh
            .load_state
            .call(&mut fresh.store, (state,))
            .map_err(e)?;
        fresh.next = std::mem::take(&mut self.next);
        *self = fresh;
        Ok(())
    }

    /// The toy's imports, answered from the store's [`Host`].
    fn linker(engine: &Engine) -> Result<Linker<Host>, String> {
        let mut linker = Linker::<Host>::new(engine);
        let e = |e: wasmtime::Error| format!("{e:?}");
        let mut console = linker.instance("toy:host/console@0.1.0").map_err(e)?;
        console
            .func_wrap(
                "print",
                |mut s: StoreContextMut<'_, Host>, (msg,): (String,)| {
                    s.data_mut().lines.push(msg);
                    Ok(())
                },
            )
            .map_err(e)?;
        let mut kept = linker.instance("toy:host/store@0.1.0").map_err(e)?;
        kept.func_wrap("get", |s: StoreContextMut<'_, Host>, (key,): (String,)| {
            Ok((s.data().store.get(&key).copied(),))
        })
        .map_err(e)?;
        kept.func_wrap(
            "set",
            |mut s: StoreContextMut<'_, Host>, (key, value): (String, i64)| {
                s.data_mut().store.insert(key, value);
                Ok(())
            },
        )
        .map_err(e)?;
        let mut clock = linker.instance("toy:host/clock@0.1.0").map_err(e)?;
        clock
            .func_wrap("now", |s: StoreContextMut<'_, Host>, (): ()| {
                Ok((s.data().now,))
            })
            .map_err(e)?;
        let mut tasks = linker.instance("toy:host/tasks@0.1.0").map_err(e)?;
        tasks
            .func_wrap("wake", |mut s: StoreContextMut<'_, Host>, (at,): (i64,)| {
                s.data_mut().wake = at;
                Ok(())
            })
            .map_err(e)?;
        Ok(linker)
    }

    /// `component` instantiated with the store as `store` holds it.
    fn instance(
        engine: Engine,
        component: Component,
        linker: Linker<Host>,
        store: BTreeMap<String, i64>,
    ) -> Result<Self, String> {
        let e = |e: wasmtime::Error| format!("{e:?}");
        let mut st = Store::new(
            &engine,
            Host {
                lines: Vec::new(),
                store,
                now: 0,
                wake: -1,
            },
        );
        let instance = linker.instantiate(&mut st, &component).map_err(e)?;
        Ok(ComponentTier {
            run: instance.get_typed_func(&mut st, "run").map_err(e)?,
            resume: instance.get_typed_func(&mut st, "resume").map_err(e)?,
            fire: instance.get_typed_func(&mut st, "fire").map_err(e)?,
            save_state: instance.get_typed_func(&mut st, "save-state").map_err(e)?,
            load_state: instance.get_typed_func(&mut st, "load-state").map_err(e)?,
            engine,
            component,
            next: Vec::new(),
            store: st,
        })
    }
}

impl Tier for ComponentTier {
    fn set_now(&mut self, tick: i64) {
        self.store.data_mut().now = tick;
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        match self.run.call(&mut self.store, (entry.to_string(),)) {
            Ok((v,)) => Ok(v),
            Err(_) => Err(Stop::Fault),
        }
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        self.resume
            .call(&mut self.store, (now,))
            .map_err(|_| Stop::Fault)
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        self.fire
            .call(&mut self.store, (event.to_string(), payload.to_vec()))
            .map_err(|_| Stop::Fault)
    }

    fn wake(&self) -> i64 {
        self.store.data().wake
    }

    fn reload(&mut self) -> Result<(), String> {
        self.take_over(self.component.clone())
    }

    fn swap(&mut self) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a swap with no next version".into());
        }
        let next = self.next.remove(0);
        self.take_over(next)
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.store.data_mut().lines)
    }

    fn store(&self) -> BTreeMap<String, i64> {
        self.store.data().store.clone()
    }
}
