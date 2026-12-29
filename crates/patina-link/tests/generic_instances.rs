//! A host that keeps instances (`guest.instances`): a copy of each unit for each
//! handle it is attached to, its state the host's bytes. The built core module runs
//! on wasmi, with the host's imports answered here.

use std::collections::BTreeMap;
use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::calls::Router;
use patina_link::generic::{GenericBackend, GenericLinked};
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

const WIT: &str = r#"
package test:inst@0.1.0;

interface console {
    print: func(msg: string);
}

interface instances {
    load: func(unit: string, handle: u64) -> option<list<u8>>;
    save: func(unit: string, handle: u64, state: list<u8>);
}

interface mods {
    raise: func(event: u64, handle: u64, payload: list<u8>);
}

world guest {
    import console;
    import instances;
    import mods;
    export run: func(entry: string, handle: u64) -> s64;
    export hear: func(handler: u64, handle: u64, payload: list<u8>);
}
"#;

const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "Console": { "members": {
      "print": { "function": "test:inst/console#print", "sides": "host", "call_modes": ["write"] }
    } }
  },
  "guest": {
    "world": "test:inst/guest",
    "entry": "run",
    "print": "Console.print",
    "instances": { "load": "test:inst/instances#load", "save": "test:inst/instances#save" },
    "mods": { "raise": "test:inst/mods#raise", "hear": "hear" }
  },
  "surface": {
    "version": 1,
    "kinds": { "thing": { "class": "attached", "shape": "body" } },
    "sides": { "host": { "role": "authority" } },
    "lowering": { "members": { "test:console": { "inline": "nothing" } } }
  }
}"#;

const PRELUDE: &str = r#"
host type Console: unit
host let console: Console = "test:console"
host fn Console.print(msg: string) = "Console.print"
"#;

const SCRIPT: &str = r#"
thing Counter {
    var count = 0
    var names: [string] = []

    event bumped(by: int)

    fn bump() -> int {
        count += 1
        names.add("n{count}")
        if names.count > 4 {
            names = []
        }
        emit bumped(by: count)
        return count
    }
}

thing Watcher {
    var heard = 0
    needs counter: Counter

    on counter.bumped(by: int) {
        heard += by
    }

    fn total() -> int {
        return heard
    }
}
"#;

/// The identity of the mod `things`' unit `unit`: how the module names it to the host.
fn identity(unit: &str) -> String {
    patina_sema::unit_identity("things", unit)
}

/// What the host keeps: each unit's bytes for each handle it is attached to, by the
/// unit's identity.
#[derive(Default)]
struct Host {
    states: BTreeMap<(String, u64), Vec<u8>>,
    saves: usize,
    lines: Vec<String>,
    /// What the runs raised, not yet handed to its handlers: the event, the handle it
    /// is about, its values' bytes.
    raised: Vec<(u64, i64, Vec<u8>)>,
}

fn memory(c: &Caller<'_, Host>) -> Memory {
    c.get_export("memory")
        .and_then(Extern::into_memory)
        .expect("a memory")
}

fn read(c: &Caller<'_, Host>, p: i32, n: i32) -> Vec<u8> {
    let mut bytes = vec![0; n as usize];
    memory(c)
        .read(c, p as u32 as usize, &mut bytes)
        .expect("in memory");
    bytes
}

struct Instance {
    store: Store<Host>,
    memory: Memory,
    run: TypedFunc<(i32, i32, i64), i64>,
    hear: TypedFunc<(i64, i64, i32, i32), ()>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
    router: Router,
}

impl Instance {
    fn new((core, router): (Vec<u8>, Router)) -> Instance {
        let engine = Engine::default();
        let module = Module::new(&engine, &core).expect("wasmi takes the module");
        let mut store = Store::new(&engine, Host::default());
        let mut linker = <Linker<Host>>::new(&engine);
        linker
            .func_wrap(
                "test:inst/console@0.1.0",
                "print",
                |mut c: Caller<'_, Host>, p: i32, n: i32| {
                    let line = String::from_utf8_lossy(&read(&c, p, n)).into_owned();
                    c.data_mut().lines.push(line);
                },
            )
            .expect("print");
        linker
            .func_wrap(
                "test:inst/instances@0.1.0",
                "load",
                |mut c: Caller<'_, Host>, p: i32, n: i32, handle: i64, ret: i32| {
                    let unit = String::from_utf8_lossy(&read(&c, p, n)).into_owned();
                    let state = c.data().states.get(&(unit, handle as u64)).cloned();
                    let mut area = [0u8; 12];
                    if let Some(bytes) = state {
                        let realloc = c
                            .get_export("cabi_realloc")
                            .and_then(Extern::into_func)
                            .expect("cabi_realloc")
                            .typed::<(i32, i32, i32, i32), i32>(&c)
                            .expect("its type");
                        let at = realloc
                            .call(&mut c, (0, 0, 1, bytes.len() as i32))
                            .expect("room");
                        memory(&c)
                            .write(&mut c, at as u32 as usize, &bytes)
                            .expect("the bytes");
                        area[0] = 1;
                        area[4..8].copy_from_slice(&at.to_le_bytes());
                        area[8..].copy_from_slice(&(bytes.len() as i32).to_le_bytes());
                    }
                    memory(&c)
                        .write(&mut c, ret as u32 as usize, &area)
                        .expect("the answer");
                },
            )
            .expect("load");
        linker
            .func_wrap(
                "test:inst/instances@0.1.0",
                "save",
                |mut c: Caller<'_, Host>, p: i32, n: i32, handle: i64, bp: i32, bn: i32| {
                    let unit = String::from_utf8_lossy(&read(&c, p, n)).into_owned();
                    let bytes = read(&c, bp, bn);
                    let host = c.data_mut();
                    host.saves += 1;
                    host.states.insert((unit, handle as u64), bytes);
                },
            )
            .expect("save");
        linker
            .func_wrap(
                "test:inst/mods@0.1.0",
                "raise",
                |mut c: Caller<'_, Host>, event: i64, handle: i64, p: i32, n: i32| {
                    let payload = read(&c, p, n);
                    c.data_mut().raised.push((event as u64, handle, payload));
                },
            )
            .expect("raise");
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiates");
        Instance {
            memory: instance.get_memory(&store, "memory").expect("memory"),
            run: instance.get_typed_func(&store, "run").expect("run"),
            hear: instance.get_typed_func(&store, "hear").expect("hear"),
            router,
            realloc: instance
                .get_typed_func(&store, "cabi_realloc")
                .expect("cabi_realloc"),
            store,
        }
    }

    /// `unit` of the mod `things` attached to `handle`: kept under its identity
    /// (`things::Counter`), as the module names it.
    fn attach(&mut self, unit: &str, handle: u64) {
        let states = &mut self.store.data_mut().states;
        states.insert((identity(unit), handle), Vec::new());
    }

    fn detach(&mut self, unit: &str, handle: u64) {
        self.store
            .data_mut()
            .states
            .remove(&(identity(unit), handle));
    }

    /// `bytes` in the module's memory.
    fn put(&mut self, bytes: &[u8]) -> (i32, i32) {
        let n = bytes.len() as i32;
        let p = (self.realloc.call(&mut self.store, (0, 0, 1, n))).expect("room");
        self.memory
            .write(&mut self.store, p as u32 as usize, bytes)
            .expect("the bytes");
        (p, n)
    }

    /// The body `entry` run about `handle`, then each handler of what it raised, a run
    /// of its own.
    fn run(&mut self, entry: &str, handle: u64) -> i64 {
        let (p, n) = self.put(entry.as_bytes());
        let answer = self
            .run
            .call(&mut self.store, (p, n, handle as i64))
            .expect("the run");
        while !self.store.data().raised.is_empty() {
            let (event, about, payload) = self.store.data_mut().raised.remove(0);
            for h in self.router.hearers(0, event) {
                let (p, n) = self.put(&payload);
                self.hear
                    .call(&mut self.store, (h.handler as i64, about, p, n))
                    .expect("the handler");
            }
        }
        answer
    }
}

/// The mod's core module, and the router that says which handler hears what.
fn built() -> (Vec<u8>, Router) {
    let wit = WitSources {
        packages: vec![("inst".into(), vec![("inst/inst.wit".into(), WIT.into())])],
    };
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "inst.pta".into(),
        text: PRELUDE.into(),
    };
    let backend = GenericBackend::new("inst", bundle, prelude).expect("the host loads");
    assert!(backend.keeps_instances());
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/things.pta", SCRIPT.into());
    let build = db.build("things", &ShapeLedger::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = build.linked.expect("a linked module");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("the component validates");
    let calls = GenericLinked::of(&linked)
        .expect("a generic link")
        .calls
        .clone();
    let router = Router::alone("things", calls).expect("registers");
    (linked.core, router)
}

#[test]
fn each_handle_has_its_own_copy_of_a_unit() {
    let mut i = Instance::new(built());
    i.attach("Counter", 1);
    i.attach("Counter", 2);
    assert_eq!(
        [1, 2, 3].map(|_| i.run("Counter.bump", 1)),
        [1, 2, 3],
        "handle 1 counts on"
    );
    assert_eq!(i.run("Counter.bump", 2), 1, "handle 2 has its own count");
    assert_eq!(i.run("Counter.bump", 1), 4);

    // Detached and attached again: a fresh copy.
    i.detach("Counter", 1);
    i.attach("Counter", 1);
    assert_eq!(i.run("Counter.bump", 1), 1);

    // A handle that doesn't carry the unit runs it on a fresh copy, kept nowhere.
    assert_eq!(i.run("Counter.bump", 7), 1);
    assert_eq!(i.run("Counter.bump", 7), 1);
    assert!(
        !i.store
            .data()
            .states
            .contains_key(&(identity("Counter"), 7))
    );
}

#[test]
fn events_are_heard_by_the_units_the_handle_carries() {
    let mut i = Instance::new(built());
    i.attach("Counter", 1);
    i.attach("Counter", 2);
    i.attach("Watcher", 2);
    i.run("Counter.bump", 1);
    i.run("Counter.bump", 2);
    i.run("Counter.bump", 2);
    assert_eq!(
        i.run("Watcher.total", 2),
        1 + 2,
        "handle 2's watcher heard both"
    );
    assert_eq!(i.run("Watcher.total", 1), 0, "handle 1 carries no watcher");
}

#[test]
fn a_run_that_changes_nothing_saves_nothing() {
    let mut i = Instance::new(built());
    i.attach("Watcher", 3);
    i.run("Watcher.total", 3);
    let saves = i.store.data().saves;
    assert_eq!(saves, 1, "the first run keeps the fresh state");
    i.run("Watcher.total", 3);
    assert_eq!(i.store.data().saves, saves, "the second changed nothing");
}

#[test]
fn a_hundred_thousand_runs_keep_memory_bounded() {
    let mut i = Instance::new(built());
    i.attach("Counter", 1);
    for _ in 0..1_000 {
        i.run("Counter.bump", 1);
    }
    let warm = i.memory.data_size(&i.store);
    for _ in 1_000..100_000 {
        i.run("Counter.bump", 1);
    }
    assert_eq!(i.memory.data_size(&i.store), warm, "the memory grew");
    assert_eq!(i.run("Counter.bump", 1), 100_001);
}
