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
