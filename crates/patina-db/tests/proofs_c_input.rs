//! Proofs of decided input and prediction rules that no test named yet
//! (`docs/decisions.md`, Input and prediction; `docs/decision-proofs.md`,
//! "Untested"). Each test names the rule it proves. Against Manifold's real host
//! bundle; without an engine it fails (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use review_backend_support::{
    Run, assets, at, backend, build, declared, items, linked, read_base, text,
};

fn engine() -> Arc<Backend> {
    backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/")
}

/// The errors of a build as (code, the text each points at, its message).
fn said(b: &patina_db::Build, src: &str) -> Vec<(&'static str, String, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                src.get(d.range.start as usize..d.range.end as usize)
                    .unwrap_or("")
                    .to_string(),
                d.message.clone(),
            )
        })
        .collect()
}

// ---- Places and speeds -------------------------------------------------------------

/// A speed for a time is a distance and a distance over a time a speed [decided
/// under the owner's delegation, 2026-11-11]: each is typed so, and one taken for the
/// other is P0301.
#[test]
fn a_speed_for_a_time_is_a_distance_and_a_distance_over_a_time_a_speed() {
    let backend = engine();
    let src = "component Runner {
    var far = 0m
    var fast = 0m/s

    on use(user: Entity) {
        let v = 18m/s
        let d: distance = v * 2s
        let s: speed = d / 4s
        far = d
        fast = s
    }
}
";
    linked(build(&backend, &[("runner.pta", src)]));
    let wrong = "component Runner {
    on use(user: Entity) {
        let v = 18m/s
        let s: speed = v * 2s
    }
}
";
    let b = build(&backend, &[("runner.pta", wrong)]);
    let got = said(&b, wrong);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0301");
    assert!(got[0].2.contains("a distance"), "{got:?}");
    let wrong = "component Runner {
    on use(user: Entity) {
        let d = 18m
        let far: distance = d / 2s
    }
}
";
    let b = build(&backend, &[("runner.pta", wrong)]);
    let got = said(&b, wrong);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0301");
    assert!(got[0].2.contains("a speed"), "{got:?}");
}

// ---- Client code -------------------------------------------------------------------

/// Client code may use `random` and `dt`: they may differ per machine [P6, P7].
#[test]
fn client_code_uses_random_and_dt() {
    let backend = engine();
    let src = "client component Sparkle {
    var seed = 0
    var spent = 0s

    on frame(dt: time) {
        seed = random(in: 1..6)
        spent += dt
        draw.ring(at: entity.position, normal: entity.position, radius: 1m)
    }
}
";
    let b = build(&backend, &[("sparkle.pta", src)]);
    assert!(said(&b, src).is_empty(), "{:?}", said(&b, src));
    assert!(b.linked.is_some());
}

/// A socket key's name part is the model's socket name, checked against the catalog:
/// one the catalog lacks is an error at the key [rung 14].
#[test]
fn a_socket_key_is_checked_against_the_catalog() {
    let backend = engine();
    let src = "client component Rope {
    on frame(dt: time) {
        draw.rope(from: entity.socket(@base:hand_q), to: entity.position, sag: 0.1)
    }
}
";
    let b = build(&backend, &[("rope.pta", src)]);
    let got = said(&b, src);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].1.contains("hand_q"), "at the key: {got:?}");
    let known = src.replace("hand_q", "hand_r");
    linked(build(&backend, &[("rope.pta", &known)]));
}

/// A mod that declares no system carries no system export: its component exports no
/// `plugin-systems`, where one with a system does [rung 15].
#[test]
fn a_mod_with_no_system_carries_no_system_export() {
    let backend = engine();
    let exports = |src: &str| -> Vec<String> {
        let l = linked(build(&backend, &[("m.pta", src)]));
        let mut names: Vec<String> = Vec::new();
        for payload in wasmparser::Parser::new(0).parse_all(&l.component) {
            if let Ok(wasmparser::Payload::ComponentExportSection(s)) = payload {
                for e in s {
                    names.push(e.unwrap().name.name.to_string());
                }
            }
        }
        names
    };
    let plain = exports(
        "component Plain {
    var n = 0

    pub fn bump() {
        n += 1
    }
}
",
    );
    assert!(
        !plain.iter().any(|e| e.contains("plugin-systems")),
        "{plain:?}"
    );
    let ticking = exports(
        "component Ticker {
    var n = 0

    on every 1s {
        n += 1
    }
}
",
    );
    assert!(
        ticking.iter().any(|e| e.contains("plugin-systems")),
        "{ticking:?}"
    );
}

// ---- Predicted code ----------------------------------------------------------------

/// The part each component's settings are sent as.
fn replication(decls: &patina_host::Value, local: &str) -> String {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return format!("{:?}", at(c, "replication"));
            }
        }
    }
    panic!("no part `{local}`")
}

/// A component with a predicted handler: its settings, and those of the components
/// it needs, reach every player's machine; a component predicted code doesn't reach
/// keeps its settings on the server [decided under the owner's delegation,
/// 2026-11-11].
#[test]
fn a_predicted_handlers_settings_and_its_needs_reach_every_machine() {
    let backend = engine();
    let src = "component Charge {
    let boost = 3
    sync var level = 0
}

component Vault {
    let depth = 2
    var held = 0
}

component Staff {
    needs charge: Charge
    let power = 2
    sync var casts = 0

    predicted on press(@game:cast) {
        casts += power + charge.boost
    }
}
";
    let l = linked(build(&backend, &[("staff.pta", src)]));
    let decls = declared(&backend, &l);
    assert!(replication(&decls, "staff--settings").contains("Replicated"));
    assert!(replication(&decls, "charge--settings").contains("Replicated"));
    assert!(replication(&decls, "vault--settings").contains("ServerOnly"));
}

/// Another mod's function predicted code calls must be marked safe there by its
/// interface (X6): an unmarked one (it raises an event) is refused at the
/// call, one that is marked is called [P3].
#[test]
fn another_mods_unmarked_function_is_refused_in_predicted_code() {
    let backend = engine();
    let mut dep = Db::new(Arc::clone(&backend));
    dep.set_assets(assets());
    dep.set_file(
        "scripts/gauge.pta",
        "pub component Gauge {
    event nudged()

    pub fn show() -> int {
        return 2
    }

    pub fn nudge() {
        emit nudged()
    }
}
"
        .to_string(),
    );
    let built = dep.build("gauges", &Default::default());
    assert!(!built.has_errors(), "{:#?}", built.diagnostics);
    let surface = dep.interface("gauges");
    assert!(
        surface
            .text
            .lines()
            .any(|l| l.contains("pub fn show() -> int") && l.contains("// predicted")),
        "{}",
        surface.text
    );
    assert!(
        !surface
            .text
            .lines()
            .any(|l| l.contains("pub fn nudge()") && l.contains("// predicted")),
        "{}",
        surface.text
    );
    let caster = |call: &str| {
        let src = format!(
            "component Wand {{
    needs gauge: Gauge
    sync var casts = 0

    predicted on press(@game:cast) {{
        casts += 1
        {call}
    }}
}}
"
        );
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_interfaces(vec![surface.clone()]);
        db.set_file("scripts/wand.pta", src.clone());
        (db.build("game", &Default::default()), src)
    };
    let (b, src) = caster("casts += gauge.show()");
    assert!(said(&b, &src).is_empty(), "{:?}", said(&b, &src));
    let (b, src) = caster("gauge.nudge()");
    let got = said(&b, &src);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].1.contains("nudge"), "at the call: {got:?}");
    // Inside `server { }` it is the server's.
    let (b, src) = caster("server { gauge.nudge() }");
    assert!(said(&b, &src).is_empty(), "{:?}", said(&b, &src));
}

/// base-logic's `Cooldown`, a dependency: its `start_for` and `ready_for` are
/// predicted on their first, whatever its `per` (`.everyone` is the Cooldown's own
/// entity's time), so a predicted press starts and asks one on its body
/// [ladder-on-base, 2026-11-21].
#[test]
fn a_per_everyone_cooldown_is_started_from_predicted_code() {
    let backend = engine();
    let cooldown = read_base("base-logic/scripts/cooldown.pta");
    assert!(
        cooldown.contains(".everyone => entity.start_cooldown(key, for: time)"),
        "per: everyone is the Cooldown's own entity's time"
    );
    let mut dep = Db::new(Arc::clone(&backend));
    dep.set_assets(assets());
    dep.set_file("scripts/cooldown.pta", cooldown);
    let built = dep.build("base-logic", &Default::default());
    assert!(!built.has_errors(), "{:#?}", built.diagnostics);
    let surface = dep.interface("base-logic");
    for f in ["pub fn start_for(", "pub fn ready_for("] {
        let line = surface
            .text
            .lines()
            .find(|l| l.contains(f))
            .unwrap_or_else(|| panic!("{f} in {}", surface.text));
        assert!(line.contains("// predicted on its first"), "{line}");
    }
    let src = "component Wand {
    needs recharge: Cooldown
    sync var casts = 0

    predicted on press(@game:cast) {
        if !recharge.ready_for(entity) { return }
        recharge.start_for(entity)
        casts += 1
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/wand.pta", src.to_string());
    let b = db.build("game", &Default::default());
    assert!(said(&b, src).is_empty(), "{:?}", said(&b, src));
    assert!(b.linked.is_some());
}

// ---- The base library's motions ----------------------------------------------------

/// base-player's motions (`base-player/scripts/motions.pta`), built as a mod of
/// their own by this compiler, with a component that starts each.
fn base_motions(backend: &Arc<Backend>) -> patina_manifold::Linked {
    let motions = read_base("base-player/scripts/motions.pta");
    linked(build(backend, &[("motions.pta", &motions)]))
}

/// The engine's `MotionStepCall` for a motion whose struct is `fields` (f64s), the
/// body at the origin moving at `velocity`, on the ground or not, step `step`, with
/// the player's movement keys pointing at `wish`.
fn step_call(
    fields: &[f64],
    velocity: [f32; 3],
    on_ground: bool,
    step: u8,
    wish: [f32; 3],
) -> Vec<u8> {
    let mut call = vec![(fields.len() * 8) as u8];
    for f in fields {
        call.extend(f.to_le_bytes());
    }
    for _ in 0..3 {
        call.extend(0f64.to_le_bytes());
    }
    for v in velocity {
        call.extend(v.to_le_bytes());
    }
    call.push(u8::from(on_ground));
    // yaw, pitch, move_axis, look.
    for _ in 0..6 {
        call.extend(0f32.to_le_bytes());
    }
    // tick, step, dt, gravity.
    call.push(0);
    call.push(step);
    call.extend(0.05f32.to_le_bytes());
    call.extend(9.81f32.to_le_bytes());
    // The input: move_up, wish, aim, jump, jump_held, sprint, sneak.
    call.extend(0f32.to_le_bytes());
    for v in wish.into_iter().chain([0.0, 0.0, -1.0]) {
        call.extend(v.to_le_bytes());
    }
    call.extend([0u8; 4]);
    call
}

/// What a step answers: the velocity it keeps, or none for an end.
fn stepped(run: &mut Run<'_>, entry: &str, call: &[u8]) -> Option<[f32; 3]> {
    let at = 6u32 << 20;
    run.m.mem.ensure(at + call.len() as u32 + 8);
    run.m.mem.write(at, call).unwrap();
    let out = run
        .call(entry, &[Val::I32(at as i32), Val::I32(call.len() as i32)])
        .unwrap();
    let (p, n) = (out[0].i32() as u32, out[1].i32() as u32);
    let bytes = run.m.mem.read(p, n).unwrap().to_vec();
    if bytes[0] != 0 {
        return None;
    }
    let f = |k: usize| f32::from_le_bytes(bytes[1 + 4 * k..5 + 4 * k].try_into().unwrap());
    Some([f(0), f(1), f(2)])
}

/// base-player's `Tether` does not respond to the movement keys: within the rope it
/// keeps the body's velocity, at the rope's length it drops the velocity along the
/// rope, and the keys change neither [the owner's decision, 2026-12-04; P4].
#[test]
fn tether_does_not_respond_to_the_movement_keys() {
    let backend = engine();
    let linked = base_motions(&backend);
    let mut run = Run::new(&linked, Scripted::new());
    let entry = "patina.motion.Tether";
    for wish in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]] {
        // Anchored at (0, 0, 0) by 10 m: the body at the anchor keeps its velocity.
        assert_eq!(
            stepped(
                &mut run,
                entry,
                &step_call(&[0.0, 0.0, 0.0, 10.0], [1.0, 2.0, 0.0], false, 3, wish)
            ),
            Some([1.0, 2.0, 0.0]),
            "keys {wish:?}"
        );
        // Anchored 20 m along x by 5 m: past the rope, the pull along it is dropped.
        assert_eq!(
            stepped(
                &mut run,
                entry,
                &step_call(&[20.0, 0.0, 0.0, 5.0], [1.0, 2.0, 0.0], false, 3, wish)
            ),
            Some([0.0, 2.0, 0.0]),
            "keys {wish:?}"
        );
    }
}

/// base-player's `Glide` started on the ground ends at its next step (`arrived`),
/// not at its first [decided under the owner's delegation, 2026-12-04].
#[test]
fn a_glide_started_on_the_ground_ends_at_its_next_step() {
    let backend = engine();
    let linked = base_motions(&backend);
    let mut run = Run::new(&linked, Scripted::new());
    let entry = "patina.motion.Glide";
    // sink 2, speed 8, steer 16.
    let glide = [2.0, 8.0, 16.0];
    assert!(
        stepped(
            &mut run,
            entry,
            &step_call(&glide, [0.0; 3], true, 0, [0.0; 3])
        )
        .is_some(),
        "its first step keeps going"
    );
    assert_eq!(
        stepped(
            &mut run,
            entry,
            &step_call(&glide, [0.0; 3], true, 1, [0.0; 3])
        ),
        None,
        "on the ground at its next step, it ends"
    );
    // In the air it keeps on.
    assert!(
        stepped(
            &mut run,
            entry,
            &step_call(&glide, [0.0; 3], false, 1, [0.0; 3])
        )
        .is_some()
    );
}

/// `entity.motion.stop()` on the body's own motion builds in predicted code, and a
/// base motion is started there through its shortcut on its own body (Tether among
/// them) [P4].
#[test]
fn predicted_code_stops_its_bodys_motion_and_tethers_it() {
    let backend = engine();
    let motions = read_base("base-player/scripts/motions.pta");
    let mut dep = Db::new(Arc::clone(&backend));
    dep.set_assets(assets());
    dep.set_file("scripts/motions.pta", motions);
    let built = dep.build("base-player", &Default::default());
    assert!(!built.has_errors(), "{:#?}", built.diagnostics);
    let surface = dep.interface("base-player");
    let src = "component Hook {
    sync var held = false

    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 30m, hits: .blocks) ?? return
        entity.motion.tether(anchor: hit.point, length: 6m, until: .released(@game:grapple))
        held = true
    }

    predicted on release(@game:grapple) {
        entity.motion.stop()
        held = false
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/hook.pta", src.to_string());
    let b = db.build("game", &Default::default());
    assert!(said(&b, src).is_empty(), "{:?}", said(&b, src));
    assert!(b.linked.is_some());
}
