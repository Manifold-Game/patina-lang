//! The third runner: the built component on wasmtime, its imports answered through
//! the component model from the toy's WIT. Where the core module on wasmi agrees
//! with the interpreter and this doesn't, the component's glue is wrong.

use std::collections::BTreeMap;

use patina_toy::run::{Stop, Tier};
use wasmtime::component::{Component, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store, StoreContextMut};

/// What the toy's imports read and write.
#[derive(Default)]
pub struct Host {
    lines: Vec<String>,
    store: BTreeMap<String, i64>,
    now: i64,
}

/// A component, instantiated.
pub struct ComponentTier {
    store: Store<Host>,
    run: TypedFunc<(String,), (i64,)>,
}

impl ComponentTier {
    pub fn new(component: &[u8], store: BTreeMap<String, i64>) -> Result<Self, String> {
        let engine = Engine::new(&Config::new()).map_err(|e| e.to_string())?;
        let component = Component::new(&engine, component).map_err(|e| format!("{e:?}"))?;
        let mut linker = Linker::<Host>::new(&engine);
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
        let mut st = Store::new(
            &engine,
            Host {
                store,
                ..Host::default()
            },
        );
        let instance = linker.instantiate(&mut st, &component).map_err(e)?;
        let run = instance
            .get_typed_func::<(String,), (i64,)>(&mut st, "run")
            .map_err(e)?;
        Ok(ComponentTier { store: st, run })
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

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.store.data_mut().lines)
    }

    fn store(&self) -> BTreeMap<String, i64> {
        self.store.data().store.clone()
    }
}
