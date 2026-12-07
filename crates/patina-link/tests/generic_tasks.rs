//! Paused calls on a generic host (`guest.tasks`): code that waits pauses, the
//! module keeps the paused call in its unit's state, tells the host when it is next
//! due (`wake`), and the host's `resume` runs what is due. The built core module
//! runs on wasmi, with the host's imports answered here.

use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

/// A host of singletons that resumes paused calls and saves the whole state.
const WIT: &str = r#"
package test:tasks@0.1.0;

interface console {
    print: func(msg: string);
}

interface tasks {
    wake: func(at: s64);
}

world guest {
    import console;
    import tasks;
    export run: func(entry: string) -> s64;
    export resume: func(now: s64);
    export save-state: func() -> list<u8>;
    export load-state: func(state: list<u8>);
}
"#;

const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "Console": { "members": {
      "print": { "function": "test:tasks/console#print", "sides": "host", "call_modes": ["write"] }
    } }
  },
  "guest": {
    "world": "test:tasks/guest",
    "entry": "run",
    "print": "Console.print",
    "tasks": { "resume": "resume", "wake": "test:tasks/tasks#wake", "rate": 10, "cancel": "Task.cancel" },
    "snapshot": { "save": "save-state", "load": "load-state" }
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
host fn Task.cancel() = "Task.cancel"
"#;

const SCRIPT: &str = r#"
thing Clock {
    var rang = 0
    var won = 0
    var beats = 0
    var beating: Task? = none

    fn ring() {
        wait 1s
        rang += 1
        print("rang {rang}")
    }

    fn slow() {
        wait 5s
    }

    fn race() {
        won = wait first {
            slow() => 1
            2s => 2
        }
    }

    fn beat() {
        while true {
            wait 1s
            beats += 1
        }
    }

    fn go() {
        start ring()
    }

    fn racing() {
        start race()
    }

    fn begin() {
        beating = start beat()
    }

    fn stop() {
        beating?.cancel()
        beating = none
    }

    fn counts() -> int {
        return rang * 10000 + won * 100 + beats
    }
}
"#;

/// What the host keeps: the wakes it was told, and the lines printed.
#[derive(Default)]
struct Host {
    wakes: Vec<i64>,
    lines: Vec<String>,
}

fn memory(c: &Caller<'_, Host>) -> Memory {
    c.get_export("memory")
        .and_then(Extern::into_memory)
        .expect("a memory")
}

struct Instance {
    store: Store<Host>,
    memory: Memory,
    run: TypedFunc<(i32, i32), i64>,
    resume: TypedFunc<i64, ()>,
    save: TypedFunc<(), i32>,
    load: TypedFunc<(i32, i32), ()>,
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
                "test:tasks/console@0.1.0",
                "print",
                |mut c: Caller<'_, Host>, p: i32, n: i32| {
                    let mut bytes = vec![0; n as usize];
                    memory(&c)
                        .read(&c, p as u32 as usize, &mut bytes)
                        .expect("in memory");
                    let line = String::from_utf8_lossy(&bytes).into_owned();
                    c.data_mut().lines.push(line);
                },
            )
            .expect("print");
        linker
            .func_wrap(
                "test:tasks/tasks@0.1.0",
                "wake",
                |mut c: Caller<'_, Host>, at: i64| c.data_mut().wakes.push(at),
            )
            .expect("wake");
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiates");
        let typed = |name: &str| instance.get_func(&store, name).expect(name);
        Instance {
            memory: instance.get_memory(&store, "memory").expect("memory"),
            run: typed("run").typed(&store).expect("run"),
            resume: typed("resume").typed(&store).expect("resume"),
            save: typed("save-state").typed(&store).expect("save-state"),
            load: typed("load-state").typed(&store).expect("load-state"),
            realloc: typed("cabi_realloc").typed(&store).expect("cabi_realloc"),
            store,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> (i32, i32) {
        let n = bytes.len() as i32;
        let p = self
            .realloc
            .call(&mut self.store, (0, 0, 1, n.max(1)))
            .expect("room");
        self.memory
            .write(&mut self.store, p as u32 as usize, bytes)
            .expect("the bytes");
        (p, n)
    }

    fn run(&mut self, entry: &str) -> i64 {
        let (p, n) = self.put(entry.as_bytes());
        self.run.call(&mut self.store, (p, n)).expect("the run")
    }

    fn resume(&mut self, now: i64) {
        self.resume.call(&mut self.store, now).expect("the resume");
    }

    /// The last wake the module asked for.
    fn wake(&self) -> Option<i64> {
        self.store.data().wakes.last().copied()
    }

    /// The host's loop: from `from` to `to`, resume at every tick the module is due.
    fn advance(&mut self, from: i64, to: i64) {
        for now in from..=to {
            if self.wake().is_some_and(|at| at >= 0 && at <= now) {
                self.resume(now);
            }
        }
    }

    fn save(&mut self) -> Vec<u8> {
        let at = self.save.call(&mut self.store, ()).expect("the save");
        let mut area = [0u8; 8];
        self.memory
            .read(&self.store, at as u32 as usize, &mut area)
            .expect("the area");
        let p = i32::from_le_bytes(area[..4].try_into().expect("4"));
        let n = i32::from_le_bytes(area[4..].try_into().expect("4"));
        let mut bytes = vec![0; n as usize];
        self.memory
            .read(&self.store, p as u32 as usize, &mut bytes)
            .expect("the state");
        bytes
    }

    fn load(&mut self, state: &[u8]) {
        let (p, n) = self.put(state);
        self.load.call(&mut self.store, (p, n)).expect("the load");
    }
}

/// The script built for a host described by `host_json` and `prelude`: its core module, or the
/// build's errors.
fn build(host_json: &str, prelude: &str, script: &str) -> Result<Vec<u8>, Vec<String>> {
    let wit = WitSources {
        packages: vec![("tasks".into(), vec![("tasks/tasks.wit".into(), WIT.into())])],
    };
    let bundle = HostBundle::from_texts(host_json, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "tasks.pta".into(),
        text: prelude.into(),
    };
    let backend = GenericBackend::new("tasks", bundle, prelude).expect("the host loads");
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/clock.pta", script.into());
    let build = db.build("clock", &ShapeLedger::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    let linked = build.linked.expect("a linked module");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("the component validates");
    Ok(linked.core)
}

fn built() -> Vec<u8> {
    build(HOST_JSON, PRELUDE, SCRIPT).unwrap_or_else(|e| panic!("{e:#?}"))
}

#[test]
fn a_wait_for_a_time_resumes_when_the_host_says_it_is_due() {
    let mut i = Instance::new(&built());
    i.run("Clock.go");
    assert_eq!(i.wake(), Some(0), "a started call runs at the next resume");
    i.resume(0);
    assert_eq!(i.wake(), Some(10), "a second, at ten ticks a second");
    let told = i.store.data().wakes.len();
    i.resume(5);
    assert_eq!(
        i.store.data().wakes.len(),
        told,
        "nothing due, nothing to tell"
    );
    assert_eq!(i.run("Clock.counts"), 0);
    i.resume(10);
    assert_eq!(i.wake(), Some(-1), "nothing left to wake");
    assert_eq!(i.store.data().lines, ["rang 1"]);
    assert_eq!(i.run("Clock.counts"), 10000);
}

#[test]
fn wait_first_takes_the_arm_that_ends_first() {
    let mut i = Instance::new(&built());
    i.run("Clock.racing");
    i.advance(0, 19);
    assert_eq!(i.run("Clock.counts"), 0, "neither arm has ended");
    i.advance(20, 20);
    assert_eq!(i.run("Clock.counts"), 200, "the two-second arm won");
    assert_eq!(i.wake(), Some(-1), "the losing arm went with the race");
}

#[test]
fn a_started_task_runs_until_cancelled() {
    let mut i = Instance::new(&built());
    i.run("Clock.begin");
    i.advance(0, 35);
    assert_eq!(i.run("Clock.counts"), 3, "a beat a second");
    i.run("Clock.stop");
    assert_eq!(i.wake(), Some(0), "the cancel is seen at the next resume");
    i.advance(36, 80);
    assert_eq!(i.run("Clock.counts"), 3, "no beat after the cancel");
    assert_eq!(i.wake(), Some(-1));
}

#[test]
fn a_paused_call_survives_a_save_and_a_load() {
    let core = built();
    let mut a = Instance::new(&core);
    a.run("Clock.begin");
    a.run("Clock.go");
    a.advance(0, 15);
    assert_eq!(a.run("Clock.counts"), 10001);
    let state = a.save();
    let wake = a.wake();

    // A fresh instance given the saved bytes carries on where the first left off.
    let mut b = Instance::new(&core);
    b.load(&state);
    assert_eq!(b.wake(), wake, "the load tells the host when to resume");
    assert_eq!(b.run("Clock.counts"), 10001, "the vars came back");
    b.advance(16, 30);
    assert_eq!(b.run("Clock.counts"), 10003, "and so did the beating task");

    // Loading nothing is a fresh start: no vars, no paused calls.
    b.load(&[]);
    assert_eq!(b.run("Clock.counts"), 0);
    assert_eq!(b.wake(), Some(-1), "the fresh start has nothing to wake");
}

#[test]
fn many_resumes_keep_memory_bounded() {
    let mut i = Instance::new(&built());
    i.run("Clock.begin");
    i.advance(0, 1_000);
    let warm = i.memory.data_size(&i.store);
    i.advance(1_001, 50_000);
    assert_eq!(i.memory.data_size(&i.store), warm, "the memory grew");
    assert_eq!(i.run("Clock.counts"), 5_000);
}

#[test]
fn code_that_waits_is_refused_on_a_host_that_resumes_nothing() {
    let without = HOST_JSON
        .replace(
            r#""tasks": { "resume": "resume", "wake": "test:tasks/tasks#wake", "rate": 10, "cancel": "Task.cancel" },"#,
            "",
        )
        .replace(r#""snapshot": { "save": "save-state", "load": "load-state" }"#, "")
        .replace(r#""print": "Console.print","#, r#""print": "Console.print""#);
    assert!(!without.contains("tasks#wake"));
    let prelude = PRELUDE.replace(r#"host fn Task.cancel() = "Task.cancel""#, "");
    let script = "
thing Later {
    fn ring() {
        wait 1s
    }

    fn go() {
        start ring()
    }
}
";
    // The checker refuses the wait where it is written, before any link.
    let errors = build(&without, &prelude, script).expect_err("refused");
    assert_eq!(
        errors,
        ["P0980 `wait` pauses here, and this host can't pause code: it resumes no paused call"],
    );
}

#[test]
fn a_wait_for_an_event_wakes_when_it_is_raised_across_saves() {
    let script = "
thing Bell {
    var heard = 0
    event rung(n: int)

    fn listen() {
        let n = wait rung
        heard = n
    }

    fn go() {
        start listen()
    }

    fn ring() {
        emit rung(n: 7)
    }

    fn got() -> int {
        return heard
    }
}
";
    let core = build(HOST_JSON, PRELUDE, script).unwrap_or_else(|e| panic!("{e:#?}"));
    let mut a = Instance::new(&core);
    a.run("Bell.go");
    a.resume(0);
    assert_eq!(
        a.wake(),
        Some(-1),
        "a wait for an event has no time to be due at"
    );

    // The paused call and what it waits for are kept with the state.
    let mut b = Instance::new(&core);
    b.load(&a.save());
    b.run("Bell.ring");
    assert_eq!(
        b.wake(),
        Some(0),
        "the event woke it: due at the next resume"
    );
    assert_eq!(b.run("Bell.got"), 0, "it takes the event when it resumes");

    // So is the event that woke it, with its values.
    let mut c = Instance::new(&core);
    c.load(&b.save());
    assert_eq!(c.wake(), Some(0));
    c.resume(1);
    assert_eq!(c.run("Bell.got"), 7);
    assert_eq!(c.wake(), Some(-1), "nothing left to wake");
}
