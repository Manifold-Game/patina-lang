//! A motion's values across the two halves of their codec (review finding P5):
//! lowering writes them where the motion starts (`patina-ir`), and the backend's
//! step entry reads them (`patina-manifold`'s `decode_cells`). The bytes lowered
//! code hands the host are run through that decoder here, both as PIR in the
//! interpreter: it must read every byte, and give back the values written. No
//! engine is needed.

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val::{self, F64, I32, I64};
use patina_interp::world::World;
use patina_interp::{Machine, NoHost};
use patina_ir::build::{FnBuilder, l};
use patina_ir::lower::flat;
use patina_ir::{Expr, MemTy, Module, ValTy};
use patina_manifold::codec;

/// Motions holding every kind of value a motion may: numbers, quantities, bools,
/// enum cases, places, and structs, `?` and enums-with-values of those. Three of
/// them, as one would take more than the engine's 64 bytes (P0851).
const SRC: &str = "pub enum Gait { walk, run, fly }
pub enum Stop { never, after(t: time), at(p: Vec3, n: int) }
pub struct Leg {
    reach: distance
    bent: bool
}

pub struct Trek: Motion {
    steps: int
    gait: Gait
    spare: Gait? = none
    wanted: Gait? = none
    target: Vec3? = none
    done: bool

    fn step(body: Body, input: StepInput) -> Step {
        return .end(.arrived)
    }
}

pub struct Stroll: Motion {
    home: Vec3? = none
    speed: speed
    leg: Leg
    other: Leg? = none
    turn: angle

    fn step(body: Body, input: StepInput) -> Step {
        return .end(.arrived)
    }
}

pub struct Halt: Motion {
    stop: Stop

    fn step(body: Body, input: StepInput) -> Step {
        return .end(.arrived)
    }
}

component Mover {
    fn trek(p: Vec3) {
        entity.motion.start(Trek(steps: -7, gait: .fly, wanted: .run, target: p, done: true))
    }
    fn stroll(p: Vec3) {
        entity.motion.start(Stroll(
            speed: 3m/s,
            leg: Leg(reach: 2m, bent: true),
            other: Leg(reach: 0.5m, bent: false),
            turn: 0rad,
        ))
    }
    fn halt_at(p: Vec3) {
        entity.motion.start(Halt(stop: .at(p: p, n: 300)))
    }
    fn halt_after(p: Vec3) {
        entity.motion.start(Halt(stop: .after(t: 4s)))
    }
    fn halt_never(p: Vec3) {
        entity.motion.start(Halt(stop: .never))
    }
}
";

/// The bytes `Mover.<go>` hands the host for motion `strukt`, read back by the
/// backend's decoder: every byte, and the values written.
fn round_trip(c: &patina_interp::front::Compiled, strukt: &str, go: &str, want: Vec<Val>) {
    let mut w = World::new(c);
    let seen: Rc<RefCell<Vec<u8>>> = Rc::default();
    let into = Rc::clone(&seen);
    w.m.host.hook = Some(Box::new(move |name, args, mem| {
        if name == "Motions.start" {
            *into.borrow_mut() = mem
                .read(args[4].i32() as u32, args[5].i32() as u32)
                .unwrap()
                .to_vec();
        }
        None
    }));
    w.call(&format!("Mover.{go}"), &[F64(1.5), F64(-2.0), F64(8.0)])
        .unwrap();
    let bytes = seen.borrow().clone();
    assert!(!bytes.is_empty(), "the motion started");
    assert!(bytes.len() <= 64, "{go}: {} bytes", bytes.len());

    // The backend's decoder for the struct, as a function of its own.
    let ty = c.prelude.strukt(strukt).expect("the struct").ty;
    let mut b = FnBuilder::new("decode", vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
    let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
    let frame = b.param(1);
    let mut k = 0;
    codec::decode_cells(&mut b, ty, p, frame, 0, &mut k);
    b.ret(vec![l(p)]);
    let mut module = Module::new();
    module.functions.push(b.finish());
    module.functions.push(codec::varint_read());
    let mut m = Machine::new(&module, NoHost);
    let (at, cells) = (m.heap_base(), m.heap_base() + 4096);
    m.mem.ensure(cells + 8 * 64);
    m.mem.write(at, &bytes).unwrap();
    let end = m
        .call("decode", &[I32(at as i32), I32(cells as i32)])
        .unwrap();
    assert_eq!(
        end[0].i32() as u32 - at,
        bytes.len() as u32,
        "{go}: the decoder read exactly the bytes the start wrote"
    );

    let tys = flat(ty);
    assert_eq!(k as usize, tys.len());
    let got: Vec<Val> = tys
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mt = match t {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            m.mem.load(mt, cells + 8 * i as u32).unwrap()
        })
        .collect();
    assert_eq!(got, want, "{go}");
}

#[test]
fn the_step_entry_reads_back_what_the_start_wrote() {
    let c = compile(SRC);
    let p = [F64(1.5), F64(-2.0), F64(8.0)];
    let zero3 = [F64(0.0), F64(0.0), F64(0.0)];
    // steps, gait, spare (none), wanted, target there and its place, done.
    let mut want: Vec<Val> = vec![I64(-7), I32(2), I32(-1), I32(1), I32(1)];
    want.extend(p);
    want.push(I32(1));
    round_trip(&c, "Trek", "trek", want);
    // home: not there; speed; leg: its reach and bent; other: there, its reach
    // and bent; turn.
    let mut want = vec![I32(0)];
    want.extend(zero3);
    want.extend([F64(3.0), F64(2.0), I32(1)]);
    want.extend([I32(1), F64(0.5), I32(0)]);
    want.push(F64(0.0));
    round_trip(&c, "Stroll", "stroll", want);
    // stop: case `at`, then `after`'s time (unused), then `at`'s place and count.
    let mut want = vec![I32(2), F64(0.0)];
    want.extend(p);
    want.push(I64(300));
    round_trip(&c, "Halt", "halt_at", want);
    // case `after` with its time.
    let mut want = vec![I32(1), F64(4.0)];
    want.extend(zero3);
    want.push(I64(0));
    round_trip(&c, "Halt", "halt_after", want);
    // case `never`.
    let mut want = vec![I32(0), F64(0.0)];
    want.extend(zero3);
    want.push(I64(0));
    round_trip(&c, "Halt", "halt_never", want);
}

/// `v.dot(w)` and `v.without(along: w)` [K14; base-lib-4]: a tether's swing keeps the
/// velocity across the rope and drops its part along it; a zero `w` leaves `v` whole.
#[test]
fn a_vec3_dotted_and_without_its_part_along_another() {
    let c = compile(
        "component Calc {\n    fn dotted(v: Vec3, w: Vec3) -> float {\n        return v.dot(w)\n    }\n    fn swung(v: Vec3, w: Vec3) -> Vec3 {\n        return v.without(along: w)\n    }\n}\n",
    );
    let mut w = World::new(&c);
    let d = w
        .call(
            "Calc.dotted",
            &[F64(1.0), F64(2.0), F64(3.0), F64(4.0), F64(-5.0), F64(6.0)],
        )
        .unwrap();
    assert_eq!(d, vec![F64(12.0)], "4 - 10 + 18");
    let s = w
        .call(
            "Calc.swung",
            &[F64(3.0), F64(4.0), F64(0.0), F64(2.0), F64(0.0), F64(0.0)],
        )
        .unwrap();
    assert_eq!(
        s,
        vec![F64(0.0), F64(4.0), F64(0.0)],
        "its x along the rope, dropped"
    );
    let z = w
        .call(
            "Calc.swung",
            &[F64(3.0), F64(4.0), F64(5.0), F64(0.0), F64(0.0), F64(0.0)],
        )
        .unwrap();
    assert_eq!(
        z,
        vec![F64(3.0), F64(4.0), F64(5.0)],
        "along nothing: all of it"
    );
}

/// The interpreter's front end over Manifold's prelude with no host's fail codes
/// (`Fail`'s one case `other`).
fn manifold_front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}

/// [`patina_interp::front::Front::compile`] over [`manifold_front`].
fn compile(src: &str) -> patina_interp::front::Compiled {
    manifold_front().compile(src)
}
