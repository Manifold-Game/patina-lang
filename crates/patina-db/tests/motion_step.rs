//! A motion's step as the engine calls it: the step call's bytes decoded into `Body`
//! and `StepInput`, the body's gravity among them (base-lib-1's engine ask E1;
//! base-lib-4), and the answer's bytes.

mod review_backend_support;

use patina_interp::Val;
use review_backend_support::*;

/// The engine's `MotionStepCall` for a motion whose struct is one float: the
/// struct's bytes, the body at the origin moving at `velocity`, on the ground or not,
/// the step's number, its length and the body's gravity.
fn step_call(field: f64, velocity: [f32; 3], step: u8, dt: f32, gravity: Option<f32>) -> Vec<u8> {
    let mut call = vec![8];
    call.extend(field.to_le_bytes());
    for _ in 0..3 {
        call.extend(0f64.to_le_bytes());
    }
    for v in velocity {
        call.extend(v.to_le_bytes());
    }
    call.push(0);
    // yaw, pitch, move_axis, look.
    for _ in 0..6 {
        call.extend(0f32.to_le_bytes());
    }
    // tick, step.
    call.push(0);
    call.push(step);
    call.extend(dt.to_le_bytes());
    if let Some(g) = gravity {
        call.extend(g.to_le_bytes());
    }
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

#[test]
fn a_step_reads_the_bodys_gravity() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "fall.pta",
            "pub struct Fall: Motion {\n    pull: float\n\n    fn step(body: Body, input: StepInput) -> Step {\n        return .keep(body.velocity * (input.gravity * pull))\n    }\n}\n\ncomponent Faller {\n    on use(user: Entity) {\n        entity.motion.start(Fall(pull: 2.0))\n    }\n}\n",
        )],
    );
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    let linked = linked(b);
    let mut run = Run::new(&linked, patina_interp::scripted::Scripted::new());
    let entry = "patina.motion.Fall";
    // Gravity 9.5 m/s², pulled twice: 19 times the velocity.
    assert_eq!(
        kept(
            &mut run,
            entry,
            &step_call(2.0, [1.0, 0.0, 0.0], 3, 0.05, Some(9.5))
        ),
        [19.0, 0.0, 0.0]
    );
    // An engine from before E1 sends none: no gravity.
    assert_eq!(
        kept(
            &mut run,
            entry,
            &step_call(2.0, [1.0, 0.0, 0.0], 3, 0.05, None)
        ),
        [0.0, 0.0, 0.0]
    );
}

/// A step call with the player's input after gravity (engine feature
/// `motion_step_input`): move_up, wish, aim, then jump, jump_held, sprint and sneak.
fn step_call_with_input(
    field: f64,
    wish: [f32; 3],
    aim: [f32; 3],
    move_up: f32,
    buttons: [bool; 4],
) -> Vec<u8> {
    let mut call = step_call(field, [0.0; 3], 0, 0.05, Some(9.81));
    call.extend(move_up.to_le_bytes());
    for v in wish.into_iter().chain(aim) {
        call.extend(v.to_le_bytes());
    }
    call.extend(buttons.map(u8::from));
    call
}

/// A motion whose answer shows what it read: `move * speed + look * rise`, and each
/// button as a power of two upward.
const STEER: &str = "pub struct Steer: Motion {\n    speed: float\n\n    fn step(body: Body, input: StepInput) -> Step {\n        let up: Vec3 = .up\n        var v = input.move * speed + input.look * input.rise\n        if input.jumped {\n            v = v + up * 1.0\n        }\n        if input.jumping {\n            v = v + up * 2.0\n        }\n        if input.sprinting {\n            v = v + up * 4.0\n        }\n        if input.sneaking {\n            v = v + up * 8.0\n        }\n        return .keep(v)\n    }\n}\n\ncomponent Steerer {\n    on use(user: Entity) {\n        entity.motion.start(Steer(speed: 2.0))\n    }\n}\n";

/// P4 revised (2026-12-01): a step reads the player's input, where the keys point,
/// where the body looks, the up keys and the buttons.
#[test]
fn a_step_reads_the_players_input() {
    let Some(backend) = backend() else { return };
    let b = build(&backend, &[("steer.pta", STEER)]);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    let linked = linked(b);
    let mut run = Run::new(&linked, patina_interp::scripted::Scripted::new());
    let entry = "patina.motion.Steer";
    // move (0.5, 0, -0.25) * 2 + look (0, 0, -1) * rise 2; jumped and sneaking: 1 + 8 up.
    assert_eq!(
        kept(
            &mut run,
            entry,
            &step_call_with_input(
                2.0,
                [0.5, 0.0, -0.25],
                [0.0, 0.0, -1.0],
                2.0,
                [true, false, false, true]
            )
        ),
        [1.0, 9.0, -2.5]
    );
    // jumping and sprinting: 2 + 4 up.
    assert_eq!(
        kept(
            &mut run,
            entry,
            &step_call_with_input(2.0, [0.0; 3], [0.0; 3], 0.0, [false, true, true, false])
        ),
        [0.0, 6.0, 0.0]
    );
    // An engine from before the input sends none: no keys, no look, no buttons.
    assert_eq!(
        kept(
            &mut run,
            entry,
            &step_call(2.0, [0.0; 3], 0, 0.05, Some(9.81))
        ),
        [0.0, 0.0, 0.0]
    );
}

/// A step that reads the input needs an engine that sends it; one that doesn't read
/// it builds against any engine.
#[test]
fn reading_the_input_needs_an_engine_that_sends_it() {
    let Some(engine) = engine() else { return };
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle.description.features.remove("motion_step_input");
    let backend = std::sync::Arc::new(patina_manifold::Backend::new(bundle).expect("a backend"));
    let b = build(&backend, &[("steer.pta", STEER)]);
    assert!(b.linked.is_none(), "it doesn't link");
    let said: Vec<String> = b.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert!(
        said.iter()
            .any(|m| m.contains("motion_step_input") && m.contains("Steer")),
        "{said:?}"
    );
    let fall = "pub struct Fall: Motion {\n    pull: float\n\n    fn step(body: Body, input: StepInput) -> Step {\n        return .keep(body.velocity * (input.gravity * pull))\n    }\n}\n";
    let b = build(&backend, &[("fall.pta", fall)]);
    assert!(b.linked.is_some(), "{:?}", b.diagnostics);
}
