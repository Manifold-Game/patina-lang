//! A host member that is both read and set (`host let` and `host set` of one name):
//! `=` sets it, and `+=`, `-=`, `*=` and `/=` read it, apply the operator and set the
//! result. P0227 refuses a compound assignment to a member the host only sets, and
//! one whose receiver would be worked out twice. The built core module runs on wasmi,
//! with the host's imports answered here.

use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

const WIT: &str = r#"
package test:sets@0.1.0;

interface body {
    record vec3 { x: f32, y: f32, z: f32 }
    place: func(entity: u64) -> vec3;
    set-place: func(entity: u64, to: vec3);
    glow: func(entity: u64, to: f32);
    twin: func(entity: u64) -> u64;
}

interface instances {
    load: func(unit: string, handle: u64) -> option<list<u8>>;
    save: func(unit: string, handle: u64, state: list<u8>);
}

world guest {
    import body;
    import instances;
    export run: func(entry: string, handle: u64) -> s64;
}
"#;

const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "Body": { "members": {
      "place": { "function": "test:sets/body#place", "sides": "host", "call_modes": ["read", "write"] },
      "set_place": { "function": "test:sets/body#set-place", "sides": "host", "call_modes": ["write"] },
      "glow": { "function": "test:sets/body#glow", "sides": "host", "call_modes": ["write"] },
      "twin": { "function": "test:sets/body#twin", "sides": "host", "call_modes": ["read", "write"] }
    } }
  },
  "guest": {
    "world": "test:sets/guest",
    "entry": "run",
    "instances": { "load": "test:sets/instances#load", "save": "test:sets/instances#save" }
  },
  "surface": {
    "version": 1,
    "kinds": { "thing": { "class": "attached", "shape": "body", "receivers": { "entity": "carrier" } } },
    "sides": { "host": { "role": "authority" } },
    "types": {
      "reprs": { "vec3": { "name": "Vec3", "flat": ["f64", "f64", "f64"], "vector": true, "plain": true } },
      "handles": { "Entity": "carrier" },
      "roles": { "place": "Vec3" }
    },
    "words": { "carrier": "entity" },
    "lowering": { "members": { "test:east": { "inline": { "direction": [1, 0, 0] } } } }
  }
}"#;

/// The set member is declared before the read one: a read finds the one read
/// wherever each is.
const PRELUDE: &str = r#"
host type Vec3: vec3
host let Vec3.east: Vec3 = "test:east"
host set Entity.place: Vec3 = "Body.set_place"
host let Entity.place: Vec3 = "Body.place"
host set Entity.glow: float = "Body.glow"
host fn Entity.twin() -> Entity = "Body.twin"
"#;

const MOVER: &str = r#"
thing Mover {
    fn go() -> int {
        entity.place = .east * 2m
        entity.place += .east * 3m
        entity.place -= .east * 1m
        entity.place *= 3.0
        entity.place /= 2.0
        return round(entity.place.x / 1m)
    }

    fn through_a_let() -> int {
        let other = entity.twin()
        other.place += .east * 4m
        return round(other.place.x / 1m)
    }
}
"#;

/// What the host keeps: its one entity's place, every `set-place` and `twin` call.
#[derive(Default)]
struct Host {
    place: [f32; 3],
    sets: usize,
    twins: usize,
}

fn memory(c: &Caller<'_, Host>) -> Memory {
    c.get_export("memory")
        .and_then(Extern::into_memory)
        .expect("a memory")
}

/// `script` built for the test host: its core module, or every error.
fn build(script: &str) -> Result<Vec<u8>, Vec<String>> {
    let wit = WitSources {
        packages: vec![("sets".into(), vec![("sets/sets.wit".into(), WIT.into())])],
    };
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "sets.pta".into(),
        text: PRELUDE.into(),
    };
    let backend = GenericBackend::new("sets", bundle, prelude).expect("the host loads");
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/mover.pta", script.into());
    let build = db.build("mover", &ShapeLedger::default());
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

/// `entry` run once on a fresh instance of the mover: its answer, and the host after.
fn run(entry: &str) -> (i64, Host) {
    let core = build(MOVER).unwrap_or_else(|e| panic!("{e:#?}"));
    let engine = Engine::default();
    let module = Module::new(&engine, &core[..]).expect("wasmi takes the module");
    let mut store = Store::new(&engine, Host::default());
    let mut linker = <Linker<Host>>::new(&engine);
    let body = "test:sets/body@0.1.0";
    linker
        .func_wrap(
            body,
            "place",
            |mut c: Caller<'_, Host>, _e: i64, ret: i32| {
                let bytes: Vec<u8> = c
                    .data()
                    .place
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                memory(&c)
                    .write(&mut c, ret as u32 as usize, &bytes)
                    .expect("the answer");
            },
        )
        .expect("place");
    linker
        .func_wrap(
            body,
            "set-place",
            |mut c: Caller<'_, Host>, _e: i64, x: f32, y: f32, z: f32| {
                c.data_mut().place = [x, y, z];
                c.data_mut().sets += 1;
            },
        )
        .expect("set-place");
    linker
        .func_wrap(body, "glow", |_: Caller<'_, Host>, _e: i64, _to: f32| {})
        .expect("glow");
    linker
        .func_wrap(body, "twin", |mut c: Caller<'_, Host>, e: i64| {
            c.data_mut().twins += 1;
            e
        })
        .expect("twin");
    let instances = "test:sets/instances@0.1.0";
    linker
        .func_wrap(
            instances,
            "load",
            |mut c: Caller<'_, Host>, _p: i32, _n: i32, _h: i64, ret: i32| {
                memory(&c)
                    .write(&mut c, ret as u32 as usize, &[0; 12])
                    .expect("none");
            },
        )
        .expect("load");
    linker
        .func_wrap(
            instances,
            "save",
            |_: Caller<'_, Host>, _p: i32, _n: i32, _h: i64, _bp: i32, _bn: i32| {},
        )
        .expect("save");
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiates");
    let mem = instance.get_memory(&store, "memory").expect("memory");
    let realloc: TypedFunc<(i32, i32, i32, i32), i32> = instance
        .get_typed_func(&store, "cabi_realloc")
        .expect("cabi_realloc");
    let run: TypedFunc<(i32, i32, i64), i64> = instance.get_typed_func(&store, "run").expect("run");
    let p = realloc
        .call(&mut store, (0, 0, 1, entry.len() as i32))
        .expect("room for the name");
    mem.write(&mut store, p as u32 as usize, entry.as_bytes())
        .expect("the name");
    let answer = run
        .call(&mut store, (p, entry.len() as i32, 7))
        .expect("the run");
    (answer, store.into_data())
}

#[test]
fn a_member_read_and_set_takes_every_assignment() {
    let (x, host) = run("Mover.go");
    assert_eq!(x, 6, "((2 + 3 - 1) * 3) / 2 metres east");
    assert_eq!(host.place, [6.0, 0.0, 0.0]);
    assert_eq!(host.sets, 5, "each assignment one set");
}

#[test]
fn a_compound_assignment_through_a_let_works_its_receiver_out_once() {
    let (x, host) = run("Mover.through_a_let");
    assert_eq!(x, 4);
    assert_eq!(
        host.twins, 1,
        "the `let` worked `twin()` out; `+=` read the local"
    );
}

fn refused(body: &str) -> Vec<String> {
    let script = format!("thing Mover {{\n    fn go() {{\n        {body}\n    }}\n}}\n");
    build(&script).expect_err("refused")
}

#[test]
fn a_compound_assignment_to_a_member_only_set_is_p0227() {
    let errors = refused("entity.glow += 1.0");
    assert!(errors.iter().any(|e| e.starts_with("P0227")), "{errors:#?}");
}

#[test]
fn a_compound_assignment_whose_receiver_is_a_call_is_p0227() {
    let errors = refused("entity.twin().place += .east * 1m");
    assert!(
        errors
            .iter()
            .any(|e| e.starts_with("P0227") && e.contains("twice")),
        "{errors:#?}"
    );
}

#[test]
fn a_member_set_with_a_value_of_another_type_is_refused() {
    let errors = refused("entity.place += 2m");
    assert!(!errors.is_empty());
}
