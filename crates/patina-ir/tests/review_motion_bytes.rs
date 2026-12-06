//! A struct handed to the host as bytes (a motion's values): every field the step
//! entry reads is written, in the form it reads (review finding P5, encoder half).
//! The round trip through the backend's own decoder is
//! `patina-db/tests/review_ir_motion.rs`.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use crate::support::compile;
use patina_interp::Val::F64;
use patina_interp::world::World;

const GLIDE: &str = "pub struct Glide: Motion {
    target: Vec3? = none
    speed: speed
    fn step(body: Body, input: StepInput) -> Step {
        if let t = target { return .keep((t - body.position).normal * speed) }
        return .end(.arrived)
    }
}

component Mover {
    sync var casts = 0

    fn to(p: Vec3) {
        entity.motion.start(Glide(target: p, speed: 3m/s))
    }

    fn nowhere() {
        entity.motion.start(Glide(speed: 3m/s))
    }
}
";

/// Each motion started: its name and its bytes.
type Started = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

/// The bytes each `motion.start` handed over, with the motion's name.
fn started(w: &mut World<'_>) -> Started {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let into = Rc::clone(&seen);
    w.m.host.hook = Some(Box::new(move |name, args, mem| {
        if name == "Motions.start" {
            // The entity (handle, id), then the motion: name and bytes.
            let text = |p: usize| {
                mem.read(args[p].i32() as u32, args[p + 1].i32() as u32)
                    .unwrap()
                    .to_vec()
            };
            into.borrow_mut()
                .push((String::from_utf8(text(2)).unwrap(), text(4)));
        }
        None
    }));
    seen
}

#[test]
fn an_optional_field_of_a_motion_is_written_with_its_tag() {
    let c = compile(GLIDE);
    let mut w = World::new(&c);
    let seen = started(&mut w);
    w.call("Mover.to", &[F64(1.5), F64(-2.0), F64(8.0)])
        .unwrap();
    w.call("Mover.nowhere", &[]).unwrap();
    let seen = seen.borrow();
    let floats = |xs: &[f64]| -> Vec<u8> { xs.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let mut there = vec![1u8];
    there.extend(floats(&[1.5, -2.0, 8.0, 3.0]));
    assert_eq!(seen[0], ("glide".to_string(), there));
    let mut missing = vec![0u8];
    missing.extend(floats(&[3.0]));
    assert_eq!(seen[1], ("glide".to_string(), missing));
}
