//! Tier 2: the built component's core module, run on wasmi.
//!
//! What the generic backend linked runs here as the toy host would run it: the
//! module imports the toy's WIT functions the canonical ABI's way and exports
//! `run(entry: string) -> s64`, `cabi_realloc` and its memory. This tier answers
//! each import from the WIT's core signature alone (`store.get`'s `option<s64>`
//! comes back through a return area: a flag byte, then the value at eight), and
//! calls `run`; the module itself loads and saves persisted vars and hears what a
//! body raised. A test crate runs the component itself on wasmtime, which checks
//! the component's glue too.

use std::collections::BTreeMap;

use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

use super::{Stop, Tier};

/// What the toy's imports read and write.
#[derive(Default)]
struct Host {
    lines: Vec<String>,
    store: BTreeMap<String, i64>,
    now: i64,
}

/// The core module, instantiated.
pub struct Wasm {
    store: Store<Host>,
    memory: Memory,
    run: TypedFunc<(i32, i32), i64>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

/// The interfaces of `toy:host@0.1.0`, as the core module imports them.
const CONSOLE: &str = "toy:host/console@0.1.0";
const STORE: &str = "toy:host/store@0.1.0";
const CLOCK: &str = "toy:host/clock@0.1.0";

fn memory(caller: &Caller<'_, Host>) -> Result<Memory, wasmi::Error> {
    caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or_else(|| wasmi::Error::new("the module exports no memory"))
}

/// The string at `p`, `n` bytes long.
fn text(caller: &Caller<'_, Host>, p: i32, n: i32) -> Result<String, wasmi::Error> {
    let mut bytes = vec![0; n as usize];
    memory(caller)?
        .read(caller, p as u32 as usize, &mut bytes)
        .map_err(|e| wasmi::Error::new(format!("a string: {e}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl Wasm {
    /// Instantiate core module `core`, with the store as `store` holds it.
    pub fn new(core: &[u8], store: BTreeMap<String, i64>) -> Result<Wasm, String> {
        let engine = Engine::default();
        let module =
            Module::new(&engine, core).map_err(|e| format!("wasmi refuses the module: {e}"))?;
        let mut st = Store::new(
            &engine,
            Host {
                store,
                ..Host::default()
            },
        );
        let mut linker = <Linker<Host>>::new(&engine);
        let wrap = |e: wasmi::errors::LinkerError| format!("linking: {e}");
        linker
            .func_wrap(CONSOLE, "print", |c: Caller<'_, Host>, p: i32, n: i32| {
                let line = text(&c, p, n)?;
                let mut c = c;
                c.data_mut().lines.push(line);
                Ok(())
            })
            .map_err(wrap)?;
        linker
            .func_wrap(
                STORE,
                "get",
                |mut c: Caller<'_, Host>, p: i32, n: i32, ret: i32| {
                    let key = text(&c, p, n)?;
                    let v = c.data().store.get(&key).copied();
                    let mut area = [0u8; 16];
                    if let Some(v) = v {
                        area[0] = 1;
                        area[8..].copy_from_slice(&v.to_le_bytes());
                    }
                    memory(&c)?
                        .write(&mut c, ret as u32 as usize, &area)
                        .map_err(|e| wasmi::Error::new(format!("a return area: {e}")))
                },
            )
            .map_err(wrap)?;
        linker
            .func_wrap(
                STORE,
                "set",
                |mut c: Caller<'_, Host>, p: i32, n: i32, v: i64| {
                    let key = text(&c, p, n)?;
                    c.data_mut().store.insert(key, v);
                    Ok(())
                },
            )
            .map_err(wrap)?;
        linker
            .func_wrap(CLOCK, "now", |c: Caller<'_, Host>| c.data().now)
            .map_err(wrap)?;
        let instance = linker
            .instantiate_and_start(&mut st, &module)
            .map_err(|e| format!("instantiating: {e}"))?;
        let memory = instance
            .get_memory(&st, "memory")
            .ok_or("the module exports no memory")?;
        let run = instance
            .get_typed_func(&st, "run")
            .map_err(|e| format!("the module's `run`: {e}"))?;
        let realloc = instance
            .get_typed_func(&st, "cabi_realloc")
            .map_err(|e| format!("the module's `cabi_realloc`: {e}"))?;
        Ok(Wasm {
            store: st,
            memory,
            run,
            realloc,
        })
    }
}

impl Wasm {
    /// How many bytes the module's memory has: what a long run must keep bounded.
    pub fn memory_bytes(&self) -> usize {
        self.memory.data_size(&self.store)
    }
}

impl Tier for Wasm {
    fn set_now(&mut self, tick: i64) {
        self.store.data_mut().now = tick;
    }

    fn run(&mut self, entry: &str) -> Result<i64, Stop> {
        // The name goes into the module's memory as the canonical ABI passes a
        // string: allocated there, then its bytes and their count.
        let n = entry.len() as i32;
        let p = self
            .realloc
            .call(&mut self.store, (0, 0, 1, n))
            .map_err(|e| Stop::Broken(format!("`cabi_realloc`: {e}")))?;
        self.memory
            .write(&mut self.store, p as u32 as usize, entry.as_bytes())
            .map_err(|e| Stop::Broken(format!("the entry's name: {e}")))?;
        self.run
            .call(&mut self.store, (p, n))
            .map_err(|_| Stop::Fault)
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.store.data_mut().lines)
    }

    fn store(&self) -> BTreeMap<String, i64> {
        self.store.data().store.clone()
    }
}
