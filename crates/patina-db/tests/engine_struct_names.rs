//! A mod's struct or trait named like one of the engine's (`struct Body`, `trait
//! Motion`): the bare name is the mod's in its code, `engine.Body` and
//! `engine.Motion` the engine's, and a message that names both says "the engine's
//! `Motion`" (docs/decisions.md, "A mod's own type may take the name of one of the
//! engine's types"; the owner's decisions, 2026-11-14 and 2026-12-04). The engine's
//! struct is never the same type as the mod's, even one with the same fields.
//!
//! Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use patina_interp::Val;
use review_backend_support::*;

/// A mod whose own `Body` and `Motion` hide the engine's, and a motion written
/// against the engine's through `engine.`.
const FALLS: &str = "struct Body { n: int }

trait Motion {
    fn go() -> int
}

struct Runner: Motion {
    fn go() -> int => 4
}

pub struct Fall: engine.Motion {
    pull: float

    fn step(body: engine.Body, input: StepInput) -> Step {
        return .keep(body.velocity * (input.gravity * pull))
    }
}

component Faller {
    var n = 0

    fn run(m: Motion) -> int => m.go()

    fn weigh(b: engine.Body) -> bool => b.on_ground

    on use(user: Entity) {
        let b = Body(n: 3)
        n = b.n + run(Runner())
        entity.motion.start(Fall(pull: 2.0))
    }
}
";

fn errors(b: &patina_db::Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// The engine's `MotionStepCall` for a motion whose struct is one float: the
/// struct's bytes, the body at the origin moving at `velocity`, not on the ground,
/// the step's number, its length and the body's gravity.
fn step_call(field: f64, velocity: [f32; 3], gravity: f32) -> Vec<u8> {
    let mut call = vec![8];
    call.extend(field.to_le_bytes());
    for _ in 0..3 {
        call.extend(0f64.to_le_bytes());
    }
    for v in velocity {
        call.extend(v.to_le_bytes());
    }
    call.push(0);
    for _ in 0..6 {
        call.extend(0f32.to_le_bytes());
    }
    call.push(0);
    call.push(3);
    call.extend(0.05f32.to_le_bytes());
    call.extend(gravity.to_le_bytes());
    call
}

/// The velocity a step keeps, from its answer's bytes.
fn kept(run: &mut Run<'_>, entry: &str, call: &[u8]) -> [f32; 3] {
    let at = 6u32 << 20;
    run.m.mem.ensure(at + call.len() as u32 + 8);
    run.m.mem.write(at, call).unwrap();
    let out = run
        .call(entry, &[Val::I32(at as i32), Val::I32(call.len() as i32)])
        .unwrap();
    let (p, n) = (out[0].i32() as u32, out[1].i32() as u32);
    let bytes = run.m.mem.read(p, n).unwrap().to_vec();
    assert_eq!(bytes[0], 0, "a keep: {bytes:?}");
    let f = |k: usize| f32::from_le_bytes(bytes[1 + 4 * k..5 + 4 * k].try_into().unwrap());
    [f(0), f(1), f(2)]
}

/// The mod's `Body` and `Motion` are its own; the motion written against
/// `engine.Motion` and `engine.Body` is the engine's motion, stepped as any other.
#[test]
fn a_mods_struct_and_trait_take_the_engines_names() {
    let Some(backend) = backend() else { return };
    let b = build(&backend, &[("falls.pta", FALLS)]);
    assert_eq!(errors(&b), vec![]);
    let linked = linked(b);
    assert!(
        linked.pir.function("Runner.go").is_some(),
        "the mod's Motion"
    );
    let mut run = Run::new(&linked, patina_interp::scripted::Scripted::new());
    // Gravity 9.5 m/s², pulled twice: 19 times the velocity.
    assert_eq!(
        kept(
            &mut run,
            "patina.motion.Fall",
            &step_call(2.0, [1.0, 0.0, 0.0], 9.5)
        ),
        [19.0, 0.0, 0.0]
    );
}

/// The mod's `Motion` is no motion: the engine's start takes the engine's, and the
/// message says whose. Its help writes the code that offers the engine's.
#[test]
fn the_mods_trait_is_not_the_engines_and_the_message_says_whose() {
    let Some(backend) = backend() else { return };
    let src = FALLS.replace(
        "entity.motion.start(Fall(pull: 2.0))",
        "entity.motion.start(Runner())",
    );
    let b = build(&backend, &[("falls.pta", &src)]);
    let errs: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].code, "P0423");
    assert_eq!(
        errs[0].message,
        "`start`'s `motion` is the engine's `Motion`, but a Runner doesn't offer it"
    );
    assert!(
        errs[0]
            .help
            .iter()
            .any(|h| h.contains("`struct Name: engine.Motion { … }`")),
        "{:#?}",
        errs[0]
    );
}

/// An offered function that takes the mod's `Body` where the engine's trait takes
/// the engine's is P0426, and the signature it shows is written as code is.
#[test]
fn an_offer_written_with_the_mods_struct_shows_the_engines_as_code() {
    let Some(backend) = backend() else { return };
    let src = FALLS
        .replace("fn step(body: engine.Body,", "fn step(body: Body,")
        .replace("body.velocity", "input.move");
    let b = build(&backend, &[("falls.pta", &src)]);
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0426");
    assert_eq!(
        errs[0].1,
        "`step` must be exactly as the engine's `Motion` says: `fn step(body: engine.Body, input: StepInput) -> Step`"
    );
}

/// A struct of the mod's with exactly the engine's fields is still the mod's: the
/// two never stand for each other, and `engine.Body(…)` builds the engine's.
#[test]
fn the_engines_struct_and_a_mods_of_the_same_fields_are_two_types() {
    let Some(backend) = backend() else { return };
    let src = "struct Body {
    position: Vec3
    velocity: Vec3
    on_ground: bool
}

component Weigher {
    var heavy = false

    fn weigh(b: engine.Body) -> bool => b.on_ground

    fn mine(b: Body) -> bool => b.on_ground

    on use(user: Entity) {
        let theirs = engine.Body(position: entity.position, velocity: entity.position, on_ground: true)
        let ours = Body(position: entity.position, velocity: entity.position, on_ground: false)
        heavy = weigh(theirs) && mine(ours)
        heavy = weigh(ours)
        heavy = mine(theirs)
    }
}
";
    let b = build(&backend, &[("weigh.pta", src)]);
    let errs = errors(&b);
    assert_eq!(
        errs,
        vec![
            (
                "P0301",
                "`weigh`'s `b` must be the engine's Body, but this is a Body".to_string()
            ),
            (
                "P0301",
                "`mine`'s `b` must be a Body, but this is the engine's Body".to_string()
            ),
        ]
    );
}

/// The engine's struct a mod hides is reached in every place a type is written: a
/// field, a parameter, a list, an optional.
#[test]
fn engine_names_the_hidden_struct_wherever_a_type_is_written() {
    let Some(backend) = backend() else { return };
    let src = "struct Body { n: int }

trait Motion {
    fn go() -> int
}

struct Held {
    last: engine.Body?
    n: int = 0
}

component Keeper {
    var count = 0

    fn all(bodies: [engine.Body]) -> int => bodies.count

    on use(user: Entity) {
        let h = Held(last: none)
        count = all([]) + h.n
    }
}
";
    let b = build(&backend, &[("keep.pta", src)]);
    assert_eq!(errors(&b), vec![]);
}
