//! Tier 2: the built component's core module, run on wasmi.
//!
//! What the generic backend linked runs here as the toy host would run it: the
//! module imports the toy's WIT functions the canonical ABI's way and exports
//! `run(entry: string) -> s64`, `resume(now: s64)`, `fire(event: string, payload:
//! list<u8>)`, `save-state`, `load-state`, `cabi_realloc` and its memory. This tier answers
//! each import from the WIT's core signature alone (`store.get`'s `option<s64>`
//! comes back through a return area: a flag byte, then the value at eight), and
//! calls `run` and `resume`; the module itself loads and saves persisted vars,
//! hears what a body raised, keeps its paused calls and says when they are due
//! (`tasks.wake`). A reload is the host's: the state saved, a fresh instance, the
//! state loaded. A test crate runs the component itself on wasmtime, which checks
//! the component's glue too.

use std::collections::BTreeMap;

use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

use super::{Stop, Tier};

/// What the toy's imports read and write.
struct Host {
    lines: Vec<String>,
    store: BTreeMap<String, i64>,
    now: i64,
    /// What the module last gave `tasks.wake`.
    wake: i64,
}

/// The core module, instantiated.
pub struct Wasm {
    /// The module's bytes, for a reload's fresh instance.
    core: Vec<u8>,
    /// The program's later versions' modules, in order: what each swap takes up.
    next: Vec<Vec<u8>>,
    store: Store<Host>,
    memory: Memory,
    run: TypedFunc<(i32, i32), i64>,
    resume: TypedFunc<i64, ()>,
    fire: TypedFunc<(i32, i32, i32, i32), ()>,
    save_state: TypedFunc<(), i32>,
    load_state: TypedFunc<(i32, i32), ()>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

/// The interfaces of `toy:host@0.1.0`, as the core module imports them.
const CONSOLE: &str = "toy:host/console@0.1.0";
const STORE: &str = "toy:host/store@0.1.0";
const CLOCK: &str = "toy:host/clock@0.1.0";
const TASKS: &str = "toy:host/tasks@0.1.0";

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
                lines: Vec::new(),
                store,
                now: 0,
                wake: -1,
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
        linker
            .func_wrap(TASKS, "wake", |mut c: Caller<'_, Host>, at: i64| {
                c.data_mut().wake = at;
            })
            .map_err(wrap)?;
        let instance = linker
            .instantiate_and_start(&mut st, &module)
            .map_err(|e| format!("instantiating: {e}"))?;
        let memory = instance
            .get_memory(&st, "memory")
            .ok_or("the module exports no memory")?;
        let export = |name: &str| {
            instance
                .get_func(&st, name)
                .ok_or_else(|| format!("the module exports no `{name}`"))
        };
        let typed = |e: wasmi::Error| format!("an export's type: {e}");
        Ok(Wasm {
            core: core.to_vec(),
            next: Vec::new(),
            run: export("run")?.typed(&st).map_err(typed)?,
            resume: export("resume")?.typed(&st).map_err(typed)?,
            fire: export("fire")?.typed(&st).map_err(typed)?,
            save_state: export("save-state")?.typed(&st).map_err(typed)?,
            load_state: export("load-state")?.typed(&st).map_err(typed)?,
            realloc: export("cabi_realloc")?.typed(&st).map_err(typed)?,
            store: st,
            memory,
        })
    }

    /// The first of `cores` (a program's versions' modules) instantiated, with the
    /// store as `store` holds it; each swap takes up the next.
    pub fn versions(cores: &[Vec<u8>], store: BTreeMap<String, i64>) -> Result<Wasm, String> {
        let (first, rest) = cores.split_first().ok_or("a program of no versions")?;
        let mut w = Wasm::new(first, store)?;
        w.next = rest.to_vec();
        Ok(w)
    }

    /// `n` bytes of room in the module's memory, as `cabi_realloc` gives it.
    fn room(&mut self, n: i32) -> Result<i32, String> {
        self.realloc
            .call(&mut self.store, (0, 0, 1, n.max(1)))
            .map_err(|e| format!("`cabi_realloc`: {e}"))
    }

    /// `bytes` in the module's memory, as the canonical ABI passes a string or a
    /// list: where they are, and how many.
    fn put(&mut self, bytes: &[u8]) -> Result<(i32, i32), String> {
        let n = bytes.len() as i32;
        let p = self.room(n)?;
        self.memory
            .write(&mut self.store, p as u32 as usize, bytes)
            .map_err(|e| format!("bytes into the module's memory: {e}"))?;
        Ok((p, n))
    }

    /// `save-state`: the bytes its return area points at.
    fn save(&mut self) -> Result<Vec<u8>, String> {
        let area = self
            .save_state
            .call(&mut self.store, ())
            .map_err(|e| format!("`save-state`: {e}"))?;
        let mut words = [0u8; 8];
        self.memory
            .read(&self.store, area as u32 as usize, &mut words)
            .map_err(|e| format!("`save-state`'s return area: {e}"))?;
        let [p, n] = [0, 4]
            .map(|at| u32::from_le_bytes([words[at], words[at + 1], words[at + 2], words[at + 3]]));
        let mut bytes = vec![0; n as usize];
        self.memory
            .read(&self.store, p as usize, &mut bytes)
            .map_err(|e| format!("`save-state`'s bytes: {e}"))?;
        Ok(bytes)
    }

    /// `load-state`, given `bytes`.
    fn load(&mut self, bytes: &[u8]) -> Result<(), String> {
        let p = self.room(bytes.len() as i32)?;
        self.memory
            .write(&mut self.store, p as u32 as usize, bytes)
            .map_err(|e| format!("the state's bytes: {e}"))?;
        self.load_state
            .call(&mut self.store, (p, bytes.len() as i32))
            .map_err(|e| format!("`load-state`: {e}"))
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
        let p = self.room(n).map_err(Stop::Broken)?;
        self.memory
            .write(&mut self.store, p as u32 as usize, entry.as_bytes())
            .map_err(|e| Stop::Broken(format!("the entry's name: {e}")))?;
        self.run
            .call(&mut self.store, (p, n))
            .map_err(|_| Stop::Fault)
    }

    fn resume(&mut self, now: i64) -> Result<(), Stop> {
        self.resume
            .call(&mut self.store, now)
            .map_err(|_| Stop::Fault)
    }

    fn fire(&mut self, event: &str, payload: &[u8]) -> Result<(), Stop> {
        let (e, en) = self.put(event.as_bytes()).map_err(Stop::Broken)?;
        let (p, pn) = self.put(payload).map_err(Stop::Broken)?;
        self.fire
            .call(&mut self.store, (e, en, p, pn))
            .map_err(|_| Stop::Fault)
    }

    fn wake(&self) -> i64 {
        self.store.data().wake
    }

    fn reload(&mut self) -> Result<(), String> {
        let state = self.save()?;
        let mut fresh = Wasm::new(&self.core, self.store.data().store.clone())?;
        fresh.store.data_mut().now = self.store.data().now;
        fresh.load(&state)?;
        fresh.next = std::mem::take(&mut self.next);
        *self = fresh;
        Ok(())
    }

    fn swap(&mut self) -> Result<(), String> {
        if self.next.is_empty() {
            return Err("a swap with no next version".into());
        }
        let state = self.save()?;
        let core = self.next.remove(0);
        let mut fresh = Wasm::new(&core, self.store.data().store.clone())?;
        fresh.store.data_mut().now = self.store.data().now;
        fresh.load(&state)?;
        fresh.next = std::mem::take(&mut self.next);
        *self = fresh;
        Ok(())
    }

    fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.store.data_mut().lines)
    }

    fn store(&self) -> BTreeMap<String, i64> {
        self.store.data().store.clone()
    }
}
