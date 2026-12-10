//! What crosses to a generic host besides the core's own values: the carrier (the
//! handle a unit runs for) as a `u64`, a quantity in its unit as a float, and a host
//! type of a flat layout (a vector) as a WIT `record`. The built core module runs on
//! wasmi, with the host's imports answered here.

use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use wasmi::{Caller, Engine, Extern, Linker, Memory, Module, Store, TypedFunc};

const WIT: &str = r#"
package test:shapes@0.1.0;

interface body {
    record vec3 { x: f32, y: f32, z: f32 }
    nudge: func(entity: u64, by: vec3, turn: f32);
    place: func(entity: u64) -> vec3;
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
      "nudge": { "function": "test:shapes/body#nudge", "sides": "host", "call_modes": ["write"] },
      "place": { "function": "test:shapes/body#place", "sides": "host", "call_modes": ["read", "write"] }
    } }
  },
  "guest": {
    "world": "test:shapes/guest",
    "entry": "run",
    "instances": { "load": "test:shapes/instances#load", "save": "test:shapes/instances#save" }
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

const PRELUDE: &str = r#"
host type Vec3: vec3
host let Vec3.east: Vec3 = "test:east"
host fn Entity.nudge(by: Vec3, turn: angle) = "Body.nudge"
host let Entity.place: Vec3 = "Body.place"
"#;

const SCRIPT: &str = r#"
thing Pusher {
    let step = 2m

    fn push() -> int {
        entity.nudge(by: .east * step + entity.place, turn: 90deg)
        return round(entity.place.x / 1m)
    }
}
"#;

/// What the host saw: each `nudge`, and where its one entity is.
#[derive(Default)]
struct Host {
    nudges: Vec<(u64, [f32; 3], f32)>,
    place: [f32; 3],
}

fn memory(c: &Caller<'_, Host>) -> Memory {
    c.get_export("memory")
        .and_then(Extern::into_memory)
        .expect("a memory")
}

fn built() -> Vec<u8> {
    let wit = WitSources {
        packages: vec![(
            "shapes".into(),
            vec![("shapes/shapes.wit".into(), WIT.into())],
        )],
    };
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "shapes.pta".into(),
        text: PRELUDE.into(),
    };
    let backend = GenericBackend::new("shapes", bundle, prelude).expect("the host loads");
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/pusher.pta", SCRIPT.into());
    let build = db.build("pusher", &ShapeLedger::default());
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
    linked.core
}

#[test]
fn a_carrier_a_quantity_and_a_vector_cross_as_their_wit_types() {
    let engine = Engine::default();
    let module = Module::new(&engine, &built()[..]).expect("wasmi takes the module");
    let mut store = Store::new(
        &engine,
        Host {
            place: [1.5, 4.0, -1.0],
            ..Host::default()
        },
    );
    let mut linker = <Linker<Host>>::new(&engine);
    linker
        .func_wrap(
            "test:shapes/body@0.1.0",
            "nudge",
            |mut c: Caller<'_, Host>, e: i64, x: f32, y: f32, z: f32, turn: f32| {
                c.data_mut().nudges.push((e as u64, [x, y, z], turn));
                let place = &mut c.data_mut().place;
                *place = [x, y, z];
            },
        )
        .expect("nudge");
    linker
        .func_wrap(
            "test:shapes/body@0.1.0",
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
            "test:shapes/instances@0.1.0",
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
            "test:shapes/instances@0.1.0",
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
    let entry = b"Pusher.push";
    let p = realloc
        .call(&mut store, (0, 0, 1, entry.len() as i32))
        .expect("room for the name");
    mem.write(&mut store, p as u32 as usize, entry)
        .expect("the name");
    let handle = 0x0000_0001_0000_002a_u64;
    let x = run
        .call(&mut store, (p, entry.len() as i32, handle as i64))
        .expect("the run");
    assert_eq!(
        store.data().nudges,
        [(handle, [3.5, 4.0, -1.0], std::f32::consts::FRAC_PI_2)],
        "the handle as itself, metres and radians as floats, the vector as its record"
    );
    assert_eq!(
        x, 4,
        "the record came back as the vector: 3.5 m rounds to 4"
    );
}
