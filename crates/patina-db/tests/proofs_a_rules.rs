//! Decided rules of docs/decisions.md ("Components", "Events and functions", "Types
//! and values", "Failure", "Entities, players and teams" and "Networking and UI")
//! that the build shows: what it refuses, and with which code, and what it takes.
//! Each mod is built from strings through every stage against Manifold's real host
//! bundle. Fails without an engine (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_sema::Assets;
use review_backend_support::*;

/// The codes of `b`'s errors, in order (each said, should a test fail).
fn codes(b: &Build) -> Vec<&'static str> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{} {} ({})", d.code, d.message, d.file);
            d.code
        })
        .collect()
}

fn built(src: &str) -> Build {
    let backend = backend().expect("an engine");
    build(&backend, &[("mod.pta", src)])
}

/// The test mod's actions, a Simulation button and a Local one, and a stat and a
/// damage kind.
fn more_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(
        &mut a,
        "data/declarations/actions.ron",
        r#"[
    (key: "game:charge", kind: Button, scope: Simulation),
    (key: "game:zoom", kind: Button, scope: Local),
]"#,
    );
    a.add("stat", "base:stat/speed");
    a.add("damage_type", "base:fire");
    a
}

fn built_more(src: &str) -> Build {
    let backend = backend().expect("an engine");
    build_with(&backend, &[("mod.pta", src)], more_assets())
}

// ---- Events and functions -------------------------------------------------------------

/// Handlers filter by type only: a handler with `where` is refused where the `where`
/// stands, and the value condition is the handler's first line [O3].
#[test]
fn a_handler_written_with_where_is_refused() {
    let src = "component Door {
    var n = 0
    on use(by: Player) where n > 0 {
        n += 1
    }
}
";
    let b = built(src);
    assert_eq!(codes(&b), ["P0101"]);
    let (_, words) = first_error(&b);
    assert!(words.contains("`where`"), "{words}");
    // The condition as the handler's first line builds.
    let src = src.replace(
        "on use(by: Player) where n > 0 {",
        "on use(by: Player) {\n        if !(n > 0) { return }",
    );
    linked(built(&src));
}

/// A `var` reference's events aren't heard: they change at run time [T7]. A needed
/// component's are.
#[test]
fn a_var_references_events_are_refused() {
    let hinge = "component Hinge {
    event opened()
    var n = 0
}
";
    let src = format!(
        "{hinge}component Door {{
    var h: Hinge? = none
    on h.opened {{
        let x = 1
    }}
}}
"
    );
    assert_eq!(codes(&built(&src)), ["P0501"]);
    let src = format!(
        "{hinge}component Door {{
    needs h: Hinge
    var heard = 0
    on h.opened {{
        heard += 1
    }}
}}
"
    );
    linked(built(&src));
}

// ---- Types and values ------------------------------------------------------------------

/// An optional in arithmetic is P0311, the wrong type for the operator [decided
/// under the owner's delegation, 2026-11-14; the codes corrected 2026-11-20].
#[test]
fn an_optional_in_arithmetic_is_p0311() {
    let src = "component Door {
    var n: int? = none
    var m = 0
    on use(by: Player) {
        m = n + 1
    }
}
";
    assert_eq!(codes(&built(src)), ["P0311"]);
    let src = src.replace("m = n + 1", "m = (n ?? 0) + 1");
    linked(built(&src));
}

/// A default on a case's value of a mod's own enum: `.failed` is `.failed(.other)`
/// [decided under the owner's delegation, 2026-11-16]. (Its value at run time:
/// `crates/patina-ir/tests/proofs_a_values.rs`.)
#[test]
fn a_mods_own_enum_takes_a_default_on_a_cases_value() {
    let src = "enum Why { other, cold }
enum Result { done, failed(reason: Why = .other) }

component Door {
    var n = 0
    on use(by: Player) {
        let r: Result = .failed
        match r {
            .done => { n = 1 }
            .failed(reason) => {
                if reason == .other { n = 2 }
            }
        }
    }
}
";
    linked(built(src));
}

// ---- Failure ----------------------------------------------------------------------------

/// Event handlers can't fail: a handler that says it `fails` doesn't parse, and one
/// that fails is refused (P0704) [A2].
#[test]
fn an_event_handler_that_fails_is_refused() {
    let says = "enum Oops { bad }
component Door {
    on use(by: Player) fails Oops {
        fail .bad
    }
}
";
    let b = built(says);
    assert_eq!(codes(&b), ["P0101"]);
    let fails = "enum Oops { bad }
component Door {
    on use(by: Player) {
        fail .bad
    }
}
";
    assert_eq!(codes(&built(fails)), ["P0704"]);
}

// ---- Entities, players and teams -------------------------------------------------------

/// `Entity with Enemy` also has everything Enemy needs, and what those need; the
/// names a component gives its needs are its own; and when a component stops needing
/// something, the code relying on it is an error at the next build [T8].
#[test]
fn needs_of_needs_are_carried_their_names_are_private_and_a_dropped_need_is_an_error() {
    let parts = "component Health { var hp = 10 }
component Armour {
    needs health: Health
    var plates = 2
}
component Enemy { needs armour: Armour }
";
    let tower = |read: &str| {
        format!(
            "{parts}component Tower {{
    var seen = 0
    fn hit(foe: Entity with Enemy) {{
        seen = {read}
    }}
}}
"
        )
    };
    // A need's need, by its component's name.
    linked(built(&tower("foe.Health.hp + foe.Armour.plates")));
    // The name Enemy gives its need is Enemy's own.
    assert_eq!(codes(&built(&tower("foe.armour.plates"))), ["P0205"]);
    // Armour no longer needs Health: the tower's read of it is an error.
    let dropped =
        tower("foe.Health.hp + foe.Armour.plates").replace("    needs health: Health\n", "");
    assert_eq!(codes(&built(&dropped)), ["P0212"]);
}

/// A score computes only, so the damage pipeline's calls (each a change) are refused
/// in one, at the call [H3; reach].
#[test]
fn a_score_is_refused_the_damage_pipelines_calls() {
    let backend = backend().expect("an engine");
    let brain = r#"Brain(
    id: "m:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "m:seen", filter: Unreserved)],
    memories: ["m:seen"],
    kind: Some(Full(activities: [
        (id: "m:take", tree: "m:take_tree", rank: Fixed(2), targets: Memory("m:seen"),
         considerations: [(input: Script("score"), max: 1.0)]),
    ])),
)
StateTree(id: "m:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Script("home"), stop_within: 1.0), Script("go")]))
"#;
    let memories = r#"[
    MemoryKind(id: "m:seen", value: Entity, ttl: Some(2.0)),
]"#;
    for (line, token) in [
        ("entity.damage(1.0, kind: @base:fire, by: entity)", "damage"),
        ("entity.heal(1.0, by: none)", "heal"),
        (
            "entity.apply_effect(@base:effect/slowness, for: 2s, by: entity)",
            "apply_effect",
        ),
    ] {
        let src = format!(
            "component Bird {{
    needs brain: Brain
    let home: Marker
    fn score(drop: ItemDrop) -> float {{
        {line}
        return 0.5
    }}
    fn go(drop: Entity) -> Outcome {{ return .done }}
}}
"
        );
        let mut a = more_assets();
        a.add_brain_data(patina_manifold::brain_defs::read(
            "bird.brain.ron",
            brain,
            &backend.slots,
        ));
        a.add_brain_data(patina_manifold::brain_defs::read(
            "bird.memories.ron",
            memories,
            &backend.slots,
        ));
        patina_manifold::brain_defs::add_engine_kinds(&mut a);
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(a);
        db.set_file("scripts/bird.pta", src.clone());
        let b = db.build(MOD, &Default::default());
        let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
        assert_eq!(errors.len(), 1, "{line}: {errors:#?}");
        assert_eq!(errors[0].code, "P0491", "{line}");
        let at = &src[errors[0].range.start as usize..errors[0].range.end as usize];
        assert_eq!(at, token, "{line}");
    }
}

// ---- Networking and UI ------------------------------------------------------------------

/// Nothing in the language names an entity's usable volume: `use.volume` is no
/// member of what the player would use.
#[test]
fn a_uses_volume_is_no_member() {
    let src = "component Hook { sync var n = 0 }
client component Lens {
    needs hook: Hook
    var n = 0
    on frame {
        if let u = me.would_use {
            n = u.volume
        }
    }
}
";
    let b = built_more(src);
    assert_eq!(codes(&b), ["P0205"]);
    assert!(first_error(&b).1.contains("`volume`"));
}

/// A press handler and `on device_changed` can't draw: they run once, and drawing is
/// `on frame`'s [P6; reach].
#[test]
fn a_press_handler_and_a_device_change_cant_draw() {
    for handler in ["on press(@game:charge)", "on device_changed(to: Device)"] {
        let src = format!(
            "component Hook {{ sync var n = 0 }}
client component Lens {{
    needs hook: Hook
    var n = 0
    {handler} {{
        n += 1
        draw.line(from: entity.position, to: entity.position)
    }}
}}
"
        );
        let b = built_more(&src);
        assert_eq!(codes(&b), ["P0860"], "{handler}");
        assert!(
            first_error(&b).1.contains("draws in `on frame`"),
            "{handler}"
        );
    }
}

/// A notice is client code's: server code is refused `notify` and keeps
/// `tell(as: .hint)` (TIER-2 A3).
#[test]
fn server_code_is_refused_a_notice() {
    let src = "component Door {
    on use(by: Player) {
        me.notify(\"hi\", level: .info)
    }
}
";
    let b = built_more(src);
    assert_eq!(codes(&b), ["P0860"]);
    assert!(first_error(&b).1.contains("`notify` is client code's"));
}

/// `entity.stat(of:)` is server code's: client code is refused it, and predicted
/// code outside `server { }`, which runs on the player's machine too.
#[test]
fn a_stat_is_refused_outside_server_code() {
    let client = "component Hook { sync var n = 0 }
client component Look {
    needs hook: Hook
    var seen = 0.0
    on frame {
        seen = entity.stat(@base:stat/speed) ?? 0.0
    }
}
";
    assert_eq!(codes(&built_more(client)), ["P0854"]);
    let predicted = "component Dash {
    sync var seen = 0.0
    predicted on press(@game:charge) {
        seen = entity.stat(@base:stat/speed) ?? 0.0
    }
}
";
    assert_eq!(codes(&built_more(predicted)), ["P0835"]);
    // Inside `server { }` it is the server's.
    let server = predicted.replace(
        "        seen = entity.stat(@base:stat/speed) ?? 0.0\n",
        "        server {\n            let s = entity.stat(@base:stat/speed) ?? 0.0\n        }\n",
    );
    linked(built_more(&server));
}

/// Another world's component read as a value is refused (P0908): it is called with
/// `?.` only as a statement, when the world is open. `crypt.open_carrier` is an
/// `Entity?` [O8; reach].
#[test]
fn another_worlds_component_read_as_a_value_is_p0908_and_its_carrier_is_bound() {
    let waves = "component Waves {
    var count = 0
    pub fn start() { count += 1 }
    pub fn total() -> int { return count }
}
";
    let gate = |line: &str| {
        format!(
            "{waves}component Gate {{
    var home: WorldSpace? = none
    var seen = 0
    on every 1s {{
        home = world.space
        if let crypt = home {{
            {line}
        }}
    }}
}}
"
        )
    };
    for line in [
        "seen = crypt.Waves?.total() ?? 0",
        "let n = crypt.Waves?.total()",
        "let c = crypt.Waves?.count",
    ] {
        let b = built(&gate(line));
        assert_eq!(codes(&b), ["P0908"], "{line}");
    }
    // The statement form, and the carrier while open.
    linked(built(&gate(
        "crypt.Waves?.start()\n            if let c = crypt.open_carrier {\n                seen += 1\n            }",
    )));
    // An entity's component read through `?.` is a value as it always was.
    let src = format!(
        "{waves}component Gate {{
    var e: Entity? = none
    var seen = 0
    on every 1s {{
        seen = e?.Waves?.total() ?? 0
    }}
}}
"
    );
    linked(built(&src));
}

/// An analytics event's name takes 64 characters at most, and an enum is not a field
/// (its case's name, as a string, is) (TIER-2 A4).
#[test]
fn an_analytics_name_takes_64_characters_and_an_enum_is_no_field() {
    let emit = |args: &str| {
        format!(
            "enum Phase {{ a, b }}
component Door {{
    var phase = Phase.a
    on use(by: Player) {{
        analytics.emit({args})
    }}
}}
"
        )
    };
    let name64 = "a".repeat(64);
    linked(built(&emit(&format!("\"{name64}\", n: 1"))));
    let name65 = "a".repeat(65);
    assert_eq!(
        codes(&built(&emit(&format!("\"{name65}\", n: 1")))),
        ["P0886"]
    );
    assert_eq!(
        codes(&built(&emit("\"wave.end\", phase: phase"))),
        ["P0888"]
    );
    // What the team counts goes as a field that is one: a bool, an int, a number, a
    // string.
    linked(built(&emit(
        "\"wave.end\", late: phase == Phase.b, n: 2, at: 1.5, team: \"red\"",
    )));
}
