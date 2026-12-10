//! Code that reaches another carrier's units on a host that keeps instances: asks
//! whether a carrier has one, reads and writes its `pub var`s, calls its `pub fn`s
//! and finds every carrier of a unit. The built core module runs on wasmi, with the
//! host's imports answered here; a carrier is a number the host hands out, and
//! despawning it drops every unit's state on it.

use std::collections::BTreeMap;
use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

const WIT: &str = r#"
package test:far@0.1.0;

interface places {
    entity: func(handle: s64) -> u64;
    despawn: func(entity: u64);
}

interface instances {
    load: func(unit: string, handle: u64) -> option<list<u8>>;
    save: func(unit: string, handle: u64, state: list<u8>);
    all: func(unit: string) -> list<u64>;
}

world guest {
    import places;
    import instances;
    export run: func(entry: string, handle: u64) -> s64;
}
"#;

const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "World": { "members": {
      "entity": { "function": "test:far/places#entity", "sides": "host", "call_modes": ["read", "write"] },
      "despawn": { "function": "test:far/places#despawn", "sides": "host", "call_modes": ["write"] }
    } }
  },
  "guest": {
    "world": "test:far/guest",
    "entry": "run",
    "instances": {
      "load": "test:far/instances#load",
      "save": "test:far/instances#save"
    },
    "find": { "all": "test:far/instances#all" }
  },
  "surface": {
    "version": 1,
    "kinds": { "thing": { "class": "attached", "shape": "body", "receivers": { "entity": "carrier" } } },
    "sides": { "host": { "role": "authority" } },
    "types": { "handles": { "Entity": "carrier" } },
    "globals": { "world": "world" },
    "lowering": { "members": { "test:world": { "inline": "nothing" } } }
  }
}"#;

const PRELUDE: &str = r#"
host type World: unit
host let world: World = "test:world"
host fn World.entity(handle: int) -> Entity = "World.entity"
host fn World.despawn(e: Entity) = "World.despawn"
"#;

const SCRIPT: &str = r#"
thing Health {
    pub var hp = 10

    pub fn hit(by: int) -> int {
        hp -= by
        return hp
    }
}

thing Attacker {
    var target = 2

    fn strike() -> int {
        if let h = world.entity(handle: target).Health? {
            return h.hit(by: 3)
        }
        return -1
    }

    fn read() -> int {
        if let h = world.entity(handle: target).Health? {
            return h.hp
        }
        return -1
    }

    fn heal() -> int {
        if let p: Entity with Health = world.entity(handle: target) {
            p.Health.hp = 42
            p.Health.hp += 1
            return p.Health.hp
        }
        return -1
    }

    fn strike_gone() -> int {
        let e = world.entity(handle: target)
        if let h = e.Health? {
            world.despawn(e: e)
            return h.hit(by: 3)
        }
        return -1
    }

    fn total() -> int {
        var sum = 0
        for e in world.all(Health) {
            if let h = e.Health? {
                sum += h.hp
            }
        }
        return sum
    }

    fn strongest() -> int {
        let most = world.all(Health).max_by(e => e.Health.hp)
        if let e = most {
            if let h = e.Health? {
                return h.hp
            }
        }
        return -1
    }
}

thing Keeper {
    var target: Entity? = none

    fn keep() -> int {
        target = world.entity(handle: 2)
        return 0
    }

    fn poke() -> int {
        if let t = target {
            if let h = t.Health? {
                return h.hit(by: 1)
            }
            return -2
        }
        return -1
    }
}

thing Pair {
    pub var n = 0

    pub fn bump() {
        n += 1
    }

    fn through_itself() -> int {
        n += 10
        if let p = entity.Pair? {
            p.bump()
        }
        n += 100
        return n
    }
}
"#;

/// What the host keeps: each unit's bytes for each handle it is attached to.
#[derive(Default)]
struct Host {
    states: BTreeMap<(String, u64), Vec<u8>>,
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

/// `bytes` copied into the module's memory through its `cabi_realloc`.
fn give(c: &mut Caller<'_, Host>, bytes: &[u8], align: i32) -> i32 {
    let realloc = c
        .get_export("cabi_realloc")
        .and_then(Extern::into_func)
        .expect("cabi_realloc")
        .typed::<(i32, i32, i32, i32), i32>(&*c)
        .expect("its type");
    let at = realloc
        .call(&mut *c, (0, 0, align, bytes.len() as i32))
        .expect("room");
    memory(c)
        .write(&mut *c, at as u32 as usize, bytes)
        .expect("the bytes");
    at
}

struct Instance {
    store: Store<Host>,
    memory: Memory,
    run: TypedFunc<(i32, i32, i64), i64>,
    realloc: TypedFunc<(i32, i32, i32, i32), i32>,
}

impl Instance {
    fn new(core: &[u8]) -> Instance {
        let engine = Engine::default();
        let module = Module::new(&engine, core).expect("wasmi takes the module");
        let mut store = Store::new(&engine, Host::default());
        let mut linker = <Linker<Host>>::new(&engine);
        let world = "test:far/places@0.1.0";
        let instances = "test:far/instances@0.1.0";
        linker
            .func_wrap(world, "entity", |_: Caller<'_, Host>, h: i64| h)
            .expect("entity");
        linker
            .func_wrap(world, "despawn", |mut c: Caller<'_, Host>, h: i64| {
                c.data_mut().states.retain(|(_, on), _| *on != h as u64);
            })
            .expect("despawn");
        linker
            .func_wrap(
                instances,
                "load",
                |mut c: Caller<'_, Host>, p: i32, n: i32, handle: i64, ret: i32| {
                    let unit = String::from_utf8_lossy(&read(&c, p, n)).into_owned();
                    let state = c.data().states.get(&(unit, handle as u64)).cloned();
                    let mut area = [0u8; 12];
                    if let Some(bytes) = state {
                        let at = give(&mut c, &bytes, 1);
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
                instances,
                "save",
                |mut c: Caller<'_, Host>, p: i32, n: i32, handle: i64, bp: i32, bn: i32| {
                    let unit = String::from_utf8_lossy(&read(&c, p, n)).into_owned();
                    let bytes = read(&c, bp, bn);
                    // A carrier that has gone keeps nothing.
                    let key = (unit, handle as u64);
                    if let Some(state) = c.data_mut().states.get_mut(&key) {
                        *state = bytes;
                    }
                },
            )
            .expect("save");
        linker
            .func_wrap(
                instances,
                "all",
                |mut c: Caller<'_, Host>, p: i32, n: i32, ret: i32| {
                    let unit = String::from_utf8_lossy(&read(&c, p, n)).into_owned();
                    let handles: Vec<u8> = c
                        .data()
                        .states
                        .keys()
                        .filter(|(u, _)| *u == unit)
                        .flat_map(|(_, h)| h.to_le_bytes())
                        .collect();
                    let count = (handles.len() / 8) as i32;
                    let at = give(&mut c, &handles, 8);
                    let mut area = [0u8; 8];
                    area[..4].copy_from_slice(&at.to_le_bytes());
                    area[4..].copy_from_slice(&count.to_le_bytes());
                    memory(&c)
                        .write(&mut c, ret as u32 as usize, &area)
                        .expect("the answer");
                },
            )
            .expect("all");
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiates");
        Instance {
            memory: instance.get_memory(&store, "memory").expect("memory"),
            run: instance.get_typed_func(&store, "run").expect("run"),
            realloc: instance
                .get_typed_func(&store, "cabi_realloc")
                .expect("cabi_realloc"),
            store,
        }
    }

    /// `unit` of the mod `things` attached to `handle`: kept under its identity
    /// (`things::Health`), as the module names it to `load`, `save` and `all`.
    fn attach(&mut self, unit: &str, handle: u64) {
        let states = &mut self.store.data_mut().states;
        states.insert(
            (patina_sema::unit_identity("things", unit), handle),
            Vec::new(),
        );
    }

    fn despawn(&mut self, handle: u64) {
        let states = &mut self.store.data_mut().states;
        states.retain(|(_, on), _| *on != handle);
    }

    fn carries(&self, unit: &str, handle: u64) -> bool {
        self.store
            .data()
            .states
            .contains_key(&(patina_sema::unit_identity("things", unit), handle))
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
}

/// `script` built for the test host: its core module, or every error.
fn build(script: &str) -> Result<Vec<u8>, Vec<String>> {
    let wit = WitSources {
        packages: vec![("far".into(), vec![("far/far.wit".into(), WIT.into())])],
    };
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "far.pta".into(),
        text: PRELUDE.into(),
    };
    let backend = GenericBackend::new("far", bundle, prelude).expect("the host loads");
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/things.pta", script.into());
    let build = db.build("things", &ShapeLedger::default());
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

fn instance() -> Instance {
    Instance::new(&build(SCRIPT).unwrap_or_else(|e| panic!("{e:#?}")))
}

#[test]
fn a_script_calls_and_reads_another_carriers_unit() {
    let mut i = instance();
    i.attach("Attacker", 1);
    i.attach("Health", 2);
    assert_eq!(i.run("Attacker.strike", 1), 7, "hit for 3 of 10");
    assert_eq!(i.run("Attacker.strike", 1), 4, "the target kept its hp");
    assert_eq!(i.run("Attacker.read", 1), 4, "read as a var");
    assert_eq!(i.run("Attacker.heal", 1), 43, "set, then added to");
    assert_eq!(i.run("Attacker.read", 1), 43);
}

#[test]
fn a_carrier_without_the_unit_is_none() {
    let mut i = instance();
    i.attach("Attacker", 1);
    // Carrier 2 carries another unit, not `Health`.
    i.attach("Pair", 2);
    assert_eq!(i.run("Attacker.strike", 1), -1, "the else arm");
    assert_eq!(i.run("Attacker.read", 1), -1);
    assert!(!i.carries("Health", 2), "and reaching for it made none");
}

#[test]
fn a_despawned_carrier_is_none() {
    let mut i = instance();
    i.attach("Attacker", 1);
    i.attach("Health", 2);
    assert_eq!(i.run("Attacker.strike", 1), 7);
    i.store.data_mut().states.retain(|(_, h), _| *h != 2);
    assert_eq!(i.run("Attacker.strike", 1), -1, "gone: the else arm");
    assert_eq!(i.run("Attacker.read", 1), -1);
}

#[test]
fn a_call_on_a_carrier_gone_since_it_was_checked_runs_on_a_fresh_copy() {
    let mut i = instance();
    i.attach("Attacker", 1);
    i.attach("Health", 2);
    assert_eq!(i.run("Attacker.strike", 1), 7);
    // Checked, then despawned in the same run: the call reads the starting hp,
    // nothing traps, and nothing is kept for the gone carrier.
    assert_eq!(i.run("Attacker.strike_gone", 1), 7);
    assert!(!i.carries("Health", 2));
}

#[test]
fn a_call_that_comes_back_to_the_callers_own_carrier_sees_and_keeps_its_changes() {
    let mut i = instance();
    i.attach("Pair", 1);
    assert_eq!(
        i.run("Pair.through_itself", 1),
        111,
        "10, then bumped, then 100"
    );
    assert_eq!(i.run("Pair.through_itself", 1), 222, "all of it kept");
}

#[test]
fn world_all_finds_every_carrier_of_a_unit() {
    let mut i = instance();
    i.attach("Attacker", 1);
    for h in [2, 4, 5] {
        i.attach("Health", h);
    }
    assert_eq!(i.run("Attacker.total", 1), 30);
    i.run("Attacker.strike", 1);
    assert_eq!(i.run("Attacker.total", 1), 27);
    assert_eq!(i.run("Attacker.strongest", 1), 10, "a list read in bulk");
}

/// The link's refusal of `script`, as the build reports it.
fn refusal(script: &str) -> String {
    let errors = build(script).expect_err("refused");
    errors.join("\n")
}

#[test]
fn a_function_that_raises_an_event_is_refused_on_another_carrier() {
    let script = r#"
thing Bell {
    pub var rung = 0
    event rang()

    pub fn ring() {
        rung += 1
        emit rang()
    }
}

thing Ringer {
    fn ring() -> int {
        if let b = world.entity(handle: 2).Bell? {
            b.ring()
        }
        return 0
    }
}
"#;
    // This host runs a call onto another carrier inside the caller's run, so the
    // checker refuses it (P0984): the event would be the caller's carrier's.
    let why = refusal(script);
    assert!(
        why.contains("P0984") && why.contains("`ring` emits `rang`"),
        "{why}"
    );
}

#[test]
fn a_var_keeps_a_carrier_between_runs_and_reads_none_of_it_once_it_has_gone() {
    let mut i = instance();
    i.attach("Keeper", 1);
    i.attach("Health", 2);
    assert_eq!(i.run("Keeper.poke", 1), -1, "nothing kept yet");
    assert_eq!(i.run("Keeper.keep", 1), 0);
    assert_eq!(i.run("Keeper.poke", 1), 9, "the kept carrier, hit");
    assert_eq!(i.run("Keeper.poke", 1), 8);
    i.despawn(2);
    assert_eq!(
        i.run("Keeper.poke", 1),
        -2,
        "kept, and gone: no `Health` on it"
    );
}
