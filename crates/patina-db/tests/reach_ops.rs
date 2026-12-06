//! Engine reach, batch 1, item 4 (`specs/reach-1.md`): `entity.damage`,
//! `entity.heal` and `entity.apply_effect`, the gameplay pipeline's ops. Each is
//! checked at the call and submitted as the mod; the bytes it submits are read back
//! through the engine's own `EntityOp` schema, so they are what the engine reads.
//! Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const POST: (u64, u64) = (4, 40);
const USER: (u64, u64) = (5, 50);

const TRAP: &str = "component Trap {
    sync var sprung = 0
    on use(other) {
        sprung += 1
        other.damage(12.5, kind: @base:fire, by: entity)
        other.heal(2.0)
        other.apply_effect(@base:effect/slowness, for: 5s, by: entity)
        entity.apply_effect(@base:effect/slowness)
    }
}
";

fn counter(h: &mut Scripted, name: &str) {
    h.parts.insert((POST.0, part(name)), vec![]);
    h.parts.insert(
        (POST.0, part(&format!("{name}--public"))),
        Bytes::default().int(0).done(),
    );
}

fn trap_assets() -> patina_sema::Assets {
    let mut a = assets();
    a.add("damage_type", "base:fire");
    a.add("effect", "base:effect/slowness");
    a
}

/// The ops a run submitted, each decoded through the engine's `EntityOp`, and the
/// (registry, key) of each asset it looked up.
type Seen = (
    Rc<RefCell<Vec<Vec<u8>>>>,
    Rc<RefCell<Vec<(String, String)>>>,
);

fn host(seen: &Seen) -> Scripted {
    let mut h = Scripted::new();
    counter(&mut h, "trap");
    h.on("manifold:entity/entity#check-ops", ok);
    let ops = Rc::clone(&seen.0);
    h.on("manifold:entity/entity#submit", move |cx, args| {
        let n = args.len();
        let bytes = cx.bytes(args[n - 3], args[n - 2]);
        // `[u32 length][op]`.
        let len = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        assert_eq!(len + 4, bytes.len(), "one op, framed");
        ops.borrow_mut().push(bytes[4..].to_vec());
        ok(cx, args)
    });
    let keys = Rc::clone(&seen.1);
    h.on("manifold:entity/entity#asset-id", move |cx, args| {
        keys.borrow_mut()
            .push((cx.text(args[0], args[1]), cx.text(args[2], args[3])));
        // `ok(some(7))`.
        let rp = args[4].i32() as u32;
        for k in 0..2 {
            cx.u64(rp + 8 * k, 0);
        }
        cx.u8(rp + 4, 1);
        cx.u32(rp + 8, 7);
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick-rate", |_, _| {
        Ok(vec![Val::I32(20)])
    });
    h
}

fn decode(backend: &patina_manifold::Backend, op: &[u8]) -> Value {
    patina_host::value::decode(
        &backend.bundle.schemas,
        &patina_host::schema::Ty::Ref("EntityOp".into()),
        op,
    )
    .expect("the op decodes as the engine's EntityOp")
}

fn variant(v: &Value) -> (&str, &Value) {
    match v {
        Value::Variant(name, Some(inner)) => (name, inner),
        other => panic!("a variant with a payload wanted: {other:?}"),
    }
}

fn entity(v: &Value) -> u64 {
    let (name, inner) = variant(v);
    assert_eq!(name, "Entity");
    uint(inner)
}

fn by(v: &Value) -> Option<u64> {
    match v {
        Value::Option(None) => None,
        Value::Option(Some(t)) => {
            let (name, inner) = variant(t);
            assert_eq!(name, "Stable", "who did it is named by lasting id");
            Some(uint(inner))
        }
        other => panic!("an option wanted: {other:?}"),
    }
}

fn f32_of(v: &Value) -> f32 {
    match v {
        Value::F32(x) => *x,
        other => panic!("an f32 wanted: {other:?}"),
    }
}

#[test]
fn each_op_reaches_the_engine_as_it_reads_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(&backend, &[("trap.pta", TRAP)], trap_assets()));
    for name in [
        "patina.host.entity.damage",
        "patina.host.entity.heal",
        "patina.host.entity.apply_effect",
    ] {
        assert!(linked.pir.function(name).is_some(), "no `{name}`");
    }
    let seen: Seen = Default::default();
    let mut run = Run::new(&linked, host(&seen));
    run.dispatch("Trap", "use", POST, USER).unwrap();
    assert_eq!(run.host().journal.last(), Some(&"commit"));

    let ops: Vec<Value> = seen
        .0
        .borrow()
        .iter()
        .map(|o| decode(&backend, o))
        .collect();
    assert_eq!(ops.len(), 4, "{ops:#?}");

    let (name, d) = variant(&ops[0]);
    assert_eq!(name, "DealDamage");
    assert_eq!(entity(at(d, "target")), USER.0);
    assert_eq!(by(d.field("attacker").unwrap()), Some(POST.1));
    assert_eq!(uint(at(d, "damage_type")), 7);
    assert_eq!(f32_of(at(d, "amount")), 12.5);

    let (name, h) = variant(&ops[1]);
    assert_eq!(name, "Heal");
    assert_eq!(entity(at(h, "target")), USER.0);
    assert_eq!(by(h.field("healer").unwrap()), None);
    assert_eq!(f32_of(at(h, "amount")), 2.0);

    // A time: `ApplyEffectFor`, 5 s at 20 ticks a second.
    let (name, e) = variant(&ops[2]);
    assert_eq!(name, "ApplyEffectFor");
    assert_eq!(entity(at(e, "target")), USER.0);
    assert_eq!(uint(at(e, "effect")), 7);
    assert_eq!(by(e.field("source").unwrap()), Some(POST.1));
    assert_eq!(uint(at(e, "level")), 1);
    assert_eq!(uint(at(e, "ticks")), 100);

    // No time: the effect's own.
    let (name, e) = variant(&ops[3]);
    assert_eq!(name, "ApplyEffect");
    assert_eq!(entity(at(e, "target")), POST.0);
    assert_eq!(by(e.field("source").unwrap()), None);

    let keys = seen.1.borrow();
    let d = &backend.bundle.description.assets;
    assert_eq!(
        *keys,
        vec![
            (d["damage_type"].clone(), "base:fire".to_string()),
            (d["effect"].clone(), "base:effect/slowness".to_string()),
            (d["effect"].clone(), "base:effect/slowness".to_string()),
        ]
    );
}

#[test]
fn an_asset_the_game_lacks_fails_the_run_at_the_call() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(&backend, &[("trap.pta", TRAP)], trap_assets()));
    let seen: Seen = Default::default();
    let mut h = host(&seen);
    // `ok(none)`.
    h.on("manifold:entity/entity#asset-id", |cx, args| {
        let rp = args[4].i32() as u32;
        for k in 0..2 {
            cx.u64(rp + 8 * k, 0);
        }
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Trap", "use", POST, USER);
    assert!(out.is_err(), "the run should fail");
    let why = run.host().failing.last().expect("a reason");
    assert!(why.contains("no damage type"), "{why}");
    assert!(seen.0.borrow().is_empty(), "nothing submitted");
    assert_ne!(run.host().journal.last(), Some(&"commit"));
}

#[test]
fn predicted_code_puts_them_in_server_blocks() {
    let Some(backend) = backend() else { return };
    let src = "component Zap {
    sync var zaps = 0
    predicted on press(@game:zap) {
        zaps += 1
        entity.damage(1.0, kind: @base:fire)
    }
}
";
    let mut a = trap_assets();
    a.add("action", "game:zap");
    let b = build_with(&backend, &[("zap.pta", src)], a.clone());
    let (code, msg) = first_error(&b);
    assert!(
        msg.contains("damage") && msg.contains("server"),
        "{code}: {msg}"
    );
    // In `server { }` it builds.
    let fixed = src.replace(
        "entity.damage(1.0, kind: @base:fire)",
        "server { entity.damage(1.0, kind: @base:fire) }",
    );
    linked(build_with(&backend, &[("zap.pta", &fixed)], a));
}

// ---- An exact hit [P5; owner-hits] -----------------------------------------------------

const STRIKE: &str = "component Trap {
    sync var sprung = 0
    on use(other) {
        sprung += 1
        other.damage(3.0, kind: @base:fire, by: entity, region: @base:head)
        let missed: HitRegion? = none
        other.damage(1.0, kind: @base:fire, region: missed)
        other.damage(2.0, kind: @base:fire)
    }
}
";

/// `entity.damage(…, region:)`: with a region it is the engine's exact hit,
/// `EntityOp::DealHit`, `DealDamage`'s fields and the region's key, which the
/// engine's own schema reads back; a region that is `none` when the call runs is
/// area damage, and a call that leaves it out is the area damage it always was.
#[test]
fn damage_given_a_region_is_an_exact_hit() {
    let Some(backend) = backend() else { return };
    let mut a = trap_assets();
    a.add("hit_region", "base:head");
    let linked = linked(build_with(&backend, &[("trap.pta", STRIKE)], a));
    for name in ["patina.host.entity.damage", "patina.host.entity.damage_at"] {
        assert!(linked.pir.function(name).is_some(), "no `{name}`");
    }
    let seen: Seen = Default::default();
    let mut run = Run::new(&linked, host(&seen));
    run.dispatch("Trap", "use", POST, USER).unwrap();
    assert_eq!(run.host().journal.last(), Some(&"commit"));
    let ops: Vec<Value> = seen
        .0
        .borrow()
        .iter()
        .map(|o| decode(&backend, o))
        .collect();
    assert_eq!(ops.len(), 3, "{ops:#?}");

    let (name, hit) = variant(&ops[0]);
    assert_eq!(name, "DealHit");
    let d = at(hit, "damage");
    assert_eq!(entity(at(d, "target")), USER.0);
    assert_eq!(by(d.field("attacker").unwrap()), Some(POST.1));
    assert_eq!(uint(at(d, "damage_type")), 7);
    assert_eq!(f32_of(at(d, "amount")), 3.0);
    assert_eq!(at(hit, "region"), &Value::Str("base:head".into()));

    // `none` when the call runs: area damage.
    let (name, d) = variant(&ops[1]);
    assert_eq!(name, "DealDamage");
    assert_eq!(by(d.field("attacker").unwrap()), None);
    assert_eq!(f32_of(at(d, "amount")), 1.0);

    // No `region:` at all: the plain damage call.
    let (name, d) = variant(&ops[2]);
    assert_eq!(name, "DealDamage");
    assert_eq!(f32_of(at(d, "amount")), 2.0);
}

/// A mod that never gives a region has no code for one: `region: none` written
/// out is the plain call, byte for byte, as leaving it out is.
#[test]
fn damage_without_a_region_is_unchanged() {
    let Some(backend) = backend() else { return };
    let mut a = trap_assets();
    a.add("hit_region", "base:head");
    let build = |body: &str| {
        linked(build_with(
            &backend,
            &[("trap.pta", &trap(body))],
            a.clone(),
        ))
    };
    let plain = build(
        "        other.damage(1.0, kind: @base:fire)
",
    );
    let none = build(
        "        other.damage(1.0, kind: @base:fire, region: none)
",
    );
    assert!(plain.pir.function("patina.host.entity.damage_at").is_none());
    let names = |l: &patina_manifold::Linked| -> Vec<String> {
        l.pir.functions.iter().map(|f| f.name.clone()).collect()
    };
    assert_eq!(names(&plain), names(&none), "`region: none` is no region");
    let exact = build(
        "        other.damage(1.0, kind: @base:fire, region: @base:head)
",
    );
    assert!(exact.pir.function("patina.host.entity.damage_at").is_some());
    assert!(exact.pir.function("patina.host.entity.damage").is_none());
}

// ---- What they cost in a mod's bytes ------------------------------------------------

/// The shipped bytes (the component without its two names sections) of mod `game`
/// of one script `src`.
fn shipped(backend: &std::sync::Arc<patina_manifold::Backend>, src: &str) -> i64 {
    use wasmparser::{Parser, Payload};
    let linked = linked(build_with(backend, &[("trap.pta", src)], trap_assets()));
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    (linked.component.len() - names) as i64
}

/// A component whose `use` handler runs `body`.
fn trap(body: &str) -> String {
    format!(
        "component Trap {{\n    sync var sprung = 0\n    on use(other) {{\n        sprung += 1\n{body}    }}\n}}\n"
    )
}

/// The gates, each the measured bytes plus a tenth, rounded down, set in the commit
/// that measured them (against engine `c9414b931f`).
const GATES: &[(&str, i64)] = &[
    ("damage, first", 5350),                              // measured 4864
    ("damage, further", 33),                              // measured 30
    ("heal, first", 4748),                                // measured 4317
    ("heal beside damage", 189),                          // measured 172
    ("apply_effect, first", 5655),                        // measured 5141
    ("apply_effect for a time, by someone, further", 35), // measured 32
];

#[test]
fn what_the_ops_cost_in_bytes() {
    let Some(backend) = backend() else { return };
    let base = shipped(&backend, &trap(""));
    let damage = "        other.damage(1.0, kind: @base:fire)\n";
    let heal = "        other.heal(1.0)\n";
    let effect = "        other.apply_effect(@base:effect/slowness)\n";
    let timed = "        other.apply_effect(@base:effect/slowness, for: 2s, by: entity)\n";
    let one_damage = shipped(&backend, &trap(damage));
    let one_effect = shipped(&backend, &trap(effect));
    let rows = [
        ("damage, first", one_damage - base),
        (
            "damage, further",
            shipped(&backend, &trap(&format!("{damage}{damage}"))) - one_damage,
        ),
        ("heal, first", shipped(&backend, &trap(heal)) - base),
        (
            "heal beside damage",
            shipped(&backend, &trap(&format!("{damage}{heal}"))) - one_damage,
        ),
        ("apply_effect, first", one_effect - base),
        (
            "apply_effect for a time, by someone, further",
            shipped(&backend, &trap(&format!("{effect}{timed}"))) - one_effect,
        ),
    ];
    for (what, bytes) in &rows {
        let gate = GATES.iter().find(|(w, _)| w == what).map(|(_, g)| *g);
        eprintln!("bytes: {what}: {bytes} (gate {gate:?})");
    }
    for (what, bytes) in &rows {
        let Some(gate) = GATES.iter().find(|(w, _)| w == what).map(|(_, g)| *g) else {
            panic!("`{what}` has no gate");
        };
        assert!(
            *bytes <= gate,
            "{what}: {bytes} bytes, over its gate of {gate}"
        );
    }
}
