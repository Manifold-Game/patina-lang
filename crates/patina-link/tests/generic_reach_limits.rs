//! What reaching past a script's own carrier needs of a generic host, refused by the
//! checker where the script writes it when the host doesn't declare it: another
//! carrier's unit needs `guest.instances` (P0984), finding every carrier of a unit
//! needs `guest.find.all` (P0989), which a host of singletons may name too, and a
//! draw needs `guest.random` (P0982). None reaches the link (P0990). Each test
//! builds a script with the database over a host written here, and reads the
//! build's errors.

use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use patina_sema::limits::Lack;

/// A host of instances: one copy of each unit for each carrier.
const INSTANCES_WIT: &str = r#"
package test:reach@0.1.0;

interface places {
    entity: func(handle: s64) -> u64;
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

const INSTANCES_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "World": { "members": {
      "entity": { "function": "test:reach/places#entity", "sides": "host", "call_modes": ["read", "write"] }
    } }
  },
  "guest": {
    "world": "test:reach/guest",
    "entry": "run",
    "instances": {
      "load": "test:reach/instances#load",
      "save": "test:reach/instances#save"
    },
    "find": { "all": "test:reach/instances#all" }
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

/// The same host keeping one copy of each unit: no `guest.instances`.
const SINGLETONS_WIT: &str = r#"
package test:reach@0.1.0;

interface places {
    entity: func(handle: s64) -> u64;
}

world guest {
    import places;
    export run: func(entry: string) -> s64;
}
"#;

const PRELUDE: &str = r#"
host type World: unit
host let world: World = "test:world"
host fn World.entity(handle: int) -> Entity = "World.entity"
"#;

/// The host's `guest.find` line.
const FIND: &str = r#",
    "find": { "all": "test:reach/instances#all" }"#;

/// The host's instances, finding no carriers.
fn without_all() -> String {
    let json = INSTANCES_JSON.replace(FIND, "");
    assert!(!json.contains("instances#all"));
    json
}

/// The host keeping one copy of each unit, finding no carriers.
fn singletons() -> String {
    let json = without_all();
    let start = json
        .find(
            r#",
    "instances""#,
        )
        .expect("the instances");
    let end = json[start..].find('}').expect("their end") + start + 1;
    let json = format!("{}{}", &json[..start], &json[end..]);
    assert!(!json.contains("instances"));
    json
}

/// The host keeping one copy of each unit, and listing the carriers each is on.
fn singletons_finding() -> (String, String) {
    let json = singletons().replace(
        r#""entry": "run""#,
        r#""entry": "run",
    "find": { "all": "test:reach/find#all" }"#,
    );
    assert!(json.contains("find#all"));
    let wit = SINGLETONS_WIT.replace(
        "world guest {",
        "interface find {
    all: func(unit: string) -> list<u64>;
}

world guest {
    import find;",
    );
    (json, wit)
}

fn backend(host_json: &str, wit: &str) -> GenericBackend {
    let wit = WitSources {
        packages: vec![("reach".into(), vec![("reach/reach.wit".into(), wit.into())])],
    };
    let bundle = HostBundle::from_texts(host_json, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "reach.pta".into(),
        text: PRELUDE.into(),
    };
    GenericBackend::new("reach", bundle, prelude).expect("the host loads")
}

/// A line's end.
const NL: char = '\n';

/// The build's errors for `script`, each as `line:col CODE message`; none when it
/// links.
fn errors(host_json: &str, wit: &str, script: &str) -> Vec<String> {
    let mut db = patina_db::Db::new(Arc::new(backend(host_json, wit)));
    db.set_file("scripts/things.pta", script.into());
    let build = db.build("things", &ShapeLedger::default());
    let errors: Vec<String> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            let before = &script[..d.range.start as usize];
            let line = before.matches(NL).count() + 1;
            let col = before.len() - before.rfind(NL).map_or(0, |i| i + 1) + 1;
            format!("{line}:{col} {} {}", d.code, d.message)
        })
        .collect();
    if errors.is_empty() {
        assert!(build.linked.is_some(), "a script that checks links");
    }
    errors
}

const HEALTH: &str = "
thing Health {
    pub var hp = 10

    pub fn hit(by: int) {
        hp -= by
    }
}
";

#[test]
fn the_limits_follow_what_the_host_declares() {
    let all = backend(INSTANCES_JSON, INSTANCES_WIT).limits().clone();
    assert!(!all.lacks(Lack::OtherCarriers) && !all.lacks(Lack::Finding));
    let some = backend(&without_all(), INSTANCES_WIT).limits().clone();
    assert!(!some.lacks(Lack::OtherCarriers) && some.lacks(Lack::Finding));
    let none = backend(&singletons(), SINGLETONS_WIT).limits().clone();
    assert!(none.lacks(Lack::OtherCarriers) && none.lacks(Lack::Finding));
    let (json, wit) = singletons_finding();
    let finds = backend(&json, &wit).limits().clone();
    assert!(finds.lacks(Lack::OtherCarriers) && !finds.lacks(Lack::Finding));
    for limits in [all, some, none, finds] {
        assert!(limits.lacks(Lack::ModCalls) && limits.lacks(Lack::FindingNear));
    }
}

#[test]
fn a_host_of_singletons_that_lists_carriers_finds_every_carrier() {
    let script = format!(
        "{HEALTH}
thing Counter {{
    fn count() -> int {{
        return world.all(Health).count
    }}
}}
"
    );
    let (json, wit) = singletons_finding();
    assert_eq!(errors(&json, &wit, &script), Vec::<String>::new());
    let refused = errors(&singletons(), SINGLETONS_WIT, &script);
    assert!(
        refused.len() == 1 && refused[0].starts_with("12:26 P0989 "),
        "{refused:#?}"
    );
}

#[test]
fn finding_every_carrier_is_refused_where_it_is_written_when_the_host_lists_none() {
    let script = format!(
        "{HEALTH}
thing Counter {{
    fn count() -> int {{
        return world.all(Health).count
    }}
}}
"
    );
    assert_eq!(
        errors(INSTANCES_JSON, INSTANCES_WIT, &script),
        Vec::<String>::new()
    );
    let refused = errors(&without_all(), INSTANCES_WIT, &script);
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(
        refused[0].starts_with("12:26 P0989 ") && refused[0].contains("`Health`"),
        "{refused:#?}"
    );
}

#[test]
fn each_reach_onto_another_carriers_unit_is_refused_where_it_is_written_on_a_host_of_singletons() {
    // The `?` that asks the carrier, and the call through what it found.
    let script = format!(
        "{HEALTH}
thing Attacker {{
    fn strike() {{
        if let h = world.entity(handle: 2).Health? {{
            h.hit(by: 3)
        }}
    }}
}}
"
    );
    assert_eq!(
        errors(INSTANCES_JSON, INSTANCES_WIT, &script),
        Vec::<String>::new()
    );
    let refused = errors(&singletons(), SINGLETONS_WIT, &script);
    assert_eq!(refused.len(), 2, "{refused:#?}");
    assert!(
        refused[0]
            .starts_with("12:20 P0984 this host can't say whether an entity carries `Health`"),
        "{refused:#?}"
    );
    assert!(
        refused[1].starts_with("13:15 P0984 `hit` runs on another entity's unit"),
        "{refused:#?}"
    );
}

#[test]
fn asking_whether_a_carrier_has_a_unit_is_refused_where_it_asks_on_a_host_of_singletons() {
    let script = format!(
        "{HEALTH}
thing Scout {{
    fn spot() -> bool {{
        if let found = world.entity(handle: 2).Health? {{
            return true
        }}
        return false
    }}
}}
"
    );
    assert_eq!(
        errors(INSTANCES_JSON, INSTANCES_WIT, &script),
        Vec::<String>::new()
    );
    let refused = errors(&singletons(), SINGLETONS_WIT, &script);
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(
        refused[0]
            .starts_with("12:24 P0984 this host can't say whether an entity carries `Health`"),
        "{refused:#?}"
    );
}

#[test]
fn a_var_keeps_an_entity_on_a_host_of_singletons_too() {
    // A kept handle needs nothing of the host's instances: it is its lasting id.
    let script = "
thing Keeper {
    var target: Entity? = none

    fn keep() {
        target = world.entity(handle: 2)
    }
}
";
    assert_eq!(
        errors(&singletons(), SINGLETONS_WIT, script),
        Vec::<String>::new()
    );
}

#[test]
fn a_wait_for_an_event_of_another_carriers_unit_is_refused_at_the_event() {
    // Its own carrier's events wake a paused call; another carrier's would need a
    // list of who waits there, which the module doesn't keep.
    let script = "
thing Health {
    pub var hp = 10
    event died()
}

thing Watcher {
    fn watch() {
        wait world.entity(handle: 2).Health.died
    }
}
";
    let refused = errors(INSTANCES_JSON, INSTANCES_WIT, script);
    assert!(
        refused.iter().any(|e| e.starts_with(
            "9:14 P0981 this host wakes a wait only on its own events and the ones it fires"
        )),
        "{refused:#?}"
    );
}

#[test]
fn a_call_onto_another_carrier_of_a_function_that_waits_is_refused_at_the_call() {
    // The call runs inside the caller's run, on the other carrier's copy: the host
    // has nowhere to keep it paused. A host that pauses code says so at the call.
    let wit = INSTANCES_WIT.replace(
        "world guest {",
        "interface tasks {\n    wake: func(handle: u64, at: s64);\n}\n\nworld guest {\n    \
         import tasks;\n    export resume: func(handle: u64, now: s64);",
    );
    let json = INSTANCES_JSON.replace(
        r#""entry": "run","#,
        r#""entry": "run",
    "tasks": { "resume": "resume", "wake": "test:reach/tasks#wake", "rate": 10 },"#,
    );
    let script = "
thing Health {
    pub var hp = 10

    pub fn heal() {
        wait 1s
        hp += 1
    }
}

thing Medic {
    fn help() {
        if let h = world.entity(handle: 2).Health? {
            h.heal()
        }
    }
}
";
    let refused = errors(&json, &wit, script);
    assert_eq!(
        refused,
        [
            "14:15 P0980 `heal` waits, and this host runs a call onto another entity's unit \
          inside this run: it can't keep that call paused"
        ],
    );
}

#[test]
fn a_draw_is_refused_where_it_is_written_unless_the_host_names_its_draw() {
    let script = "
thing Dice {
    fn roll() -> int {
        return random(in: 1..6)
    }
}
";
    let refused = errors(&singletons(), SINGLETONS_WIT, script);
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(refused[0].starts_with("4:16 P0982 "), "{refused:#?}");
    let json = singletons().replace(
        r#""entry": "run""#,
        r#""entry": "run",
    "random": "test:reach/random#draw""#,
    );
    let wit = SINGLETONS_WIT.replace(
        "world guest {",
        "interface random {
    draw: func(site: u64, subject: u64, low: s64, high: s64) -> s64;
}

world guest {
    import random;",
    );
    assert_eq!(errors(&json, &wit, script), Vec::<String>::new());
}
