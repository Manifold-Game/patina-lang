//! Paused calls on a host that keeps instances (`guest.instances` with
//! `guest.tasks`): each handle's paused calls live in its copy of the unit, saved
//! with its vars, woken and resumed by handle. The built core module runs on wasmi.

use std::collections::BTreeMap;
use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

const WIT: &str = r#"
package test:inst@0.1.0;

interface instances {
    load: func(unit: string, handle: u64) -> option<list<u8>>;
    save: func(unit: string, handle: u64, state: list<u8>);
}

interface tasks {
    wake: func(handle: u64, at: s64);
}

world guest {
    import instances;
    import tasks;
    export run: func(entry: string, handle: u64) -> s64;
    export resume: func(handle: u64, now: s64);
}
"#;

const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {},
  "guest": {
    "world": "test:inst/guest",
    "entry": "run",
    "instances": { "load": "test:inst/instances#load", "save": "test:inst/instances#save" },
    "tasks": { "resume": "resume", "wake": "test:inst/tasks#wake", "rate": 10 }
  },
  "surface": {
    "version": 1,
    "kinds": { "thing": { "class": "attached", "shape": "body" } },
    "sides": { "host": { "role": "authority" } }
  }
}"#;

const SCRIPT: &str = r#"
thing Beater {
    var beats = 0

    fn beat(every: int) {
        while true {
            wait every * 0.1s
            beats += 1
        }
    }

    fn fast() {
        start beat(1)
    }

    fn slow() {
        start beat(5)
    }

    fn count() -> int {
        return beats
    }
}
"#;

/// What the host keeps: each unit's bytes and each handle's wake.
#[derive(Default)]
struct Host {
    states: BTreeMap<(String, u64), Vec<u8>>,
    wakes: BTreeMap<u64, i64>,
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
    resume: TypedFunc<(i64, i64), ()>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

impl Instance {
    fn new(core: &[u8]) -> Instance {
        let engine = Engine::default();
        let module = Module::new(&engine, core).expect("wasmi takes the module");
        let mut store = Store::new(&engine, Host::default());
        let mut linker = <Linker<Host>>::new(&engine);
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
                    c.data_mut().states.insert((unit, handle as u64), bytes);
                },
            )
            .expect("save");
        linker
            .func_wrap(
                "test:inst/tasks@0.1.0",
                "wake",
                |mut c: Caller<'_, Host>, handle: i64, at: i64| {
                    c.data_mut().wakes.insert(handle as u64, at);
                },
            )
            .expect("wake");
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiates");
        Instance {
            memory: instance.get_memory(&store, "memory").expect("memory"),
            run: instance.get_typed_func(&store, "run").expect("run"),
            resume: instance.get_typed_func(&store, "resume").expect("resume"),
            realloc: instance
                .get_typed_func(&store, "cabi_realloc")
                .expect("cabi_realloc"),
            store,
        }
    }

    fn attach(&mut self, handle: u64) {
        let states = &mut self.store.data_mut().states;
        states.insert(("beater::Beater".into(), handle), Vec::new());
    }

    fn run(&mut self, entry: &str, handle: u64) -> i64 {
        let n = entry.len() as i32;
        let p = self
            .realloc
            .call(&mut self.store, (0, 0, 1, n))
            .expect("room for the name");
        self.memory
            .write(&mut self.store, p as u32 as usize, entry.as_bytes())
            .expect("the name");
        self.run
            .call(&mut self.store, (p, n, handle as i64))
            .expect("the run")
    }

    /// The host's loop: each tick, resume every handle whose wake has come.
    fn advance(&mut self, from: i64, to: i64) {
        for now in from..=to {
            let due: Vec<u64> = (self.store.data().wakes.iter())
                .filter(|(_, at)| (0..=now).contains(*at))
                .map(|(h, _)| *h)
                .collect();
            for handle in due {
                self.resume
                    .call(&mut self.store, (handle as i64, now))
                    .expect("the resume");
            }
        }
    }
}

fn built() -> Vec<u8> {
    built_from(SCRIPT)
}

/// `script` built for the host.
fn built_from(script: &str) -> Vec<u8> {
    let wit = WitSources {
        packages: vec![("inst".into(), vec![("inst/inst.wit".into(), WIT.into())])],
    };
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "inst.pta".into(),
        text: String::new(),
    };
    let backend = GenericBackend::new("inst", bundle, prelude).expect("the host loads");
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/beater.pta", script.into());
    let build = db.build("beater", &ShapeLedger::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    build.linked.expect("a linked module").core
}

#[test]
fn each_handle_keeps_and_wakes_its_own_paused_calls() {
    let mut i = Instance::new(&built());
    i.attach(1);
    i.attach(2);
    i.run("Beater.fast", 1);
    i.run("Beater.slow", 2);
    assert_eq!(i.store.data().wakes, [(1, 0), (2, 0)].into());
    i.advance(0, 20);
    assert_eq!(i.run("Beater.count", 1), 20, "a beat a tick");
    assert_eq!(i.run("Beater.count", 2), 4, "a beat every five ticks");
    assert_eq!(i.store.data().wakes, [(1, 21), (2, 25)].into());
}

#[test]
fn a_handles_paused_calls_go_on_in_a_fresh_module() {
    let core = built();
    let mut a = Instance::new(&core);
    a.attach(7);
    a.run("Beater.slow", 7);
    a.advance(0, 12);
    assert_eq!(a.run("Beater.count", 7), 2);

    // A new module given the host's saved bytes and wakes carries on.
    let mut b = Instance::new(&core);
    b.store.data_mut().states = a.store.data().states.clone();
    b.store.data_mut().wakes = a.store.data().wakes.clone();
    b.advance(13, 30);
    assert_eq!(b.run("Beater.count", 7), 6, "beats at 15, 20, 25 and 30");
}

#[test]
fn a_paused_call_whose_place_moved_is_dropped_and_the_vars_kept() {
    let mut a = Instance::new(&built());
    a.attach(3);
    a.run("Beater.slow", 3);
    a.advance(0, 12);
    assert_eq!(a.run("Beater.count", 3), 2);

    // The next build pauses `beat` with another local: its frame's layout moved.
    let moved = SCRIPT.replace(
        "            wait every * 0.1s
",
        "            let half = every * 0.05s
            wait half * 2
",
    );
    assert_ne!(moved, SCRIPT);
    let mut b = Instance::new(&built_from(&moved));
    b.store.data_mut().states = a.store.data().states.clone();
    b.store.data_mut().wakes = a.store.data().wakes.clone();
    b.advance(13, 40);
    assert_eq!(
        b.run("Beater.count", 3),
        2,
        "the vars came over, the call didn't"
    );
    assert_eq!(
        b.store.data().wakes[&3],
        -1,
        "nothing of the handle's waits"
    );
}
