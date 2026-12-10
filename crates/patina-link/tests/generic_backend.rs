//! The generic backend: a host described in data alone (a WIT package, a
//! `host.json` and a prelude, all written here) turns a script into a component
//! that validates, and a host function its lowering can't carry is refused when
//! the host loads.

use std::sync::Arc;

use patina_backend::{HostBackend, PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;

const WIT: &str = r#"
package test:host@0.1.0;

interface console {
    print: func(msg: string);
}

interface store {
    get: func(key: string) -> s64;
    set: func(key: string, value: s64);
    find: func(key: string) -> option<s64>;
    keys: func() -> list<string>;
    scores: func(values: list<u8>) -> list<f32>;
}

interface shapes {
    enum mood { cross, calm }
    record spot { x: f32, y: f64, mood: mood, tag: string, near: option<u32> }
    nudge: func(s: spot, by: u8) -> spot;
    take: func(n: u32) -> result<s32, mood>;
}

world guest {
    import console;
    import store;
    import shapes;
    export run: func(entry: string) -> s64;
}
"#;

fn member(function: &str) -> String {
    format!(r#"{{ "function": "{function}", "sides": "server", "call_modes": ["write"] }}"#)
}

fn host_json(extra_member: &str) -> String {
    format!(
        r#"{{
  "contract_version": "0.1.0",
  "types": {{
    "Console": {{ "members": {{ "print": {print} }} }},
    "Store": {{ "members": {{
      "get": {get}, "set": {set}, "find": {find}, "keys": {keys}, "scores": {scores}{extra_member}
    }} }},
    "Shapes": {{ "members": {{ "nudge": {nudge}, "take": {take} }} }}
  }},
  "guest": {{ "world": "test:host/guest", "entry": "run" }},
  "surface": {{
    "version": 1,
    "kinds": {{ "actor": {{ "class": "attached", "shape": "body" }} }},
    "sides": {{ "host": {{ "role": "authority" }} }},
    "lowering": {{ "members": {{
      "test:console": {{ "inline": "nothing" }},
      "test:store": {{ "inline": "nothing" }},
      "test:shapes": {{ "inline": "nothing" }}
    }} }}
  }}
}}"#,
        print = member("test:host/console#print"),
        get = member("test:host/store#get"),
        set = member("test:host/store#set"),
        find = member("test:host/store#find"),
        keys = member("test:host/store#keys"),
        scores = member("test:host/store#scores"),
        nudge = member("test:host/shapes#nudge"),
        take = member("test:host/shapes#take"),
    )
}

const PRELUDE: &str = r#"
enum Mood { calm, cross }

struct Spot {
    x: float
    y: float
    mood: Mood
    tag: string
    near: int?
}

host type Console: unit
host let console: Console = "test:console"
host fn Console.print(msg: string) = "Console.print"

host type Store: unit
host let store: Store = "test:store"
host fn Store.get(key: string) -> int = "Store.get"
host fn Store.set(key: string, value: int) = "Store.set"
host fn Store.find(key: string) -> int? = "Store.find"
host fn Store.keys() -> [string] = "Store.keys"
host fn Store.scores(values: [int]) -> [float] = "Store.scores"

host type Shapes: unit
host let shapes: Shapes = "test:shapes"
host fn Shapes.nudge(s: Spot, by: int) -> Spot = "Shapes.nudge"
host fn Shapes.take(n: int) -> int fails Mood = "Shapes.take"

host event start() = "Actor.start"
"#;

const SCRIPT: &str = r#"
actor Greeter {
    var count: int = 3
    var name: string = "greeter"

    on start {
        count = store.get("runs") + count
        store.set("runs", value: count)
        console.print(name)
    }

    fn twice(n: int) -> int {
        return n * 2
    }

    fn total() -> int {
        var sum = 0
        for k in store.keys() {
            sum = sum + (store.find(k) ?? 0)
        }
        let spot = shapes.nudge(Spot(x: 1.5, y: 2.0, mood: .calm, tag: "a", near: none), by: 3)
        if spot.mood == .cross {
            sum = sum + 1
        }
        for s in store.scores([1, 2, 3]) {
            if s > 1.0 {
                sum = sum + 1
            }
        }
        return sum + twice(count)
    }

    fn careful() -> int fails Mood {
        let n = try shapes.take(4)
        return n
    }
}
"#;

fn bundle(extra_member: &str, wit: &str) -> HostBundle {
    let wit = WitSources {
        packages: vec![(
            "test-host".into(),
            vec![("test-host/host.wit".into(), wit.into())],
        )],
    };
    HostBundle::from_texts(&host_json(extra_member), None, None, wit).expect("the bundle")
}

fn prelude(extra: &str) -> PreludeSource {
    PreludeSource {
        name: "test.pta".into(),
        text: format!("{PRELUDE}{extra}"),
    }
}

fn backend() -> GenericBackend {
    GenericBackend::new("test", bundle("", WIT), prelude("")).expect("the host loads")
}

#[test]
fn a_script_becomes_a_component_that_validates() {
    let backend = backend();
    assert_eq!(backend.debug_section(), "patina.debug");
    assert_eq!(
        backend.plans().len(),
        8,
        "every host function the prelude declares"
    );
    let mut db = patina_db::Db::new(Arc::new(backend));
    db.set_file("scripts/greeter.pta", SCRIPT.into());
    let build = db.build("greeter", &ShapeLedger::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = build.linked.expect("a linked module");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.core)
        .expect("the core module validates");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("the component validates");

    // The core module imports each host function the code calls, and exports the
    // entry, the allocator and its memory.
    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut sections = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(&linked.core) {
        match payload.expect("a payload") {
            wasmparser::Payload::ImportSection(s) => {
                for i in s.into_imports() {
                    let i = i.expect("an import");
                    imports.push(format!("{}#{}", i.module, i.name));
                }
            }
            wasmparser::Payload::ExportSection(s) => {
                for e in s {
                    exports.push(e.expect("an export").name.to_string());
                }
            }
            wasmparser::Payload::CustomSection(c) => sections.push(c.name().to_string()),
            _ => {}
        }
    }
    imports.sort();
    assert_eq!(
        imports,
        [
            "test:host/console@0.1.0#print",
            "test:host/shapes@0.1.0#nudge",
            "test:host/shapes@0.1.0#take",
            "test:host/store@0.1.0#find",
            "test:host/store@0.1.0#get",
            "test:host/store@0.1.0#keys",
            "test:host/store@0.1.0#scores",
            "test:host/store@0.1.0#set",
        ]
    );
    for e in ["run", "cabi_realloc", "memory"] {
        assert!(exports.iter().any(|x| x == e), "exports {e}: {exports:?}");
    }
    assert!(sections.iter().any(|s| s == "patina.debug"), "{sections:?}");

    // Each glue function is in the PIR, named by its member.
    let names: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    for glue in [
        "patina.call.Store.get",
        "patina.call.Shapes.take",
        "patina.generic.run",
    ] {
        assert!(names.contains(&glue), "{glue}");
    }
}

/// The reason a host is refused when it loads.
fn refused(extra_member: &str, wit: &str, extra_prelude: &str) -> String {
    match GenericBackend::new("test", bundle(extra_member, wit), prelude(extra_prelude)) {
        Ok(_) => panic!("the host loads"),
        Err(e) => e,
    }
}

#[test]
fn a_host_function_the_lowering_cant_carry_is_refused_at_load() {
    let wit = WIT.replace(
        "    scores: func",
        "    small: func(n: u16) -> s64;\n    scores: func",
    );
    let e = refused(
        r#", "small": { "function": "test:host/store#small", "sides": "server" }"#,
        &wit,
        "host fn Store.small(n: int) -> int = \"Store.small\"\n",
    );
    assert!(
        e.contains("`Store.small`") && e.contains("parameter `n`") && e.contains("`u16`"),
        "{e}"
    );
}

#[test]
fn values_that_disagree_are_refused_at_load() {
    // A count of parameters.
    let e = refused(
        r#", "wrong": { "function": "test:host/store#get", "sides": "server" }"#,
        WIT,
        "host fn Store.wrong(a: string, b: int) -> int = \"Store.wrong\"\n",
    );
    assert!(e.contains("takes 2 values"), "{e}");
    // An enum's cases.
    let wit = WIT.replace(
        "enum mood { cross, calm }",
        "enum mood { cross, calm, sleepy }",
    );
    let e = refused("", &wit, "");
    assert!(e.contains("`sleepy`"), "{e}");
    // A result the member doesn't fail with.
    let e = refused(
        r#", "plain": { "function": "test:host/shapes#take", "sides": "server" }"#,
        WIT,
        "host fn Store.plain(n: int) -> int = \"Store.plain\"\n",
    );
    assert!(e.contains("`Store.plain`"), "{e}");
}

#[test]
fn a_host_without_a_guest_world_is_refused() {
    let wit = WIT.replace("world guest", "world other");
    let e = refused("", &wit, "");
    assert!(e.contains("no world `test:host/guest`"), "{e}");
    let wit = WIT.replace(
        "export run: func(entry: string) -> s64;",
        "export run: func() -> s64;",
    );
    let e = refused("", &wit, "");
    assert!(e.contains("func(entry: string) -> s64"), "{e}");
}
