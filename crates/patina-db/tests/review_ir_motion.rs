//! A motion's values across the two halves of their codec (review finding P5):
//! lowering writes them where the motion starts (`patina-ir`), and the backend's
//! step entry reads them (`patina-manifold`'s `decode_cells`). The bytes lowered
//! code hands the host are run through that decoder here, both as PIR in the
//! interpreter: it must read every byte, and give back the values written. No
//! engine is needed.

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val::{self, F64, I32, I64};
use patina_interp::front::compile;
use patina_interp::world::World;
use patina_interp::{Machine, NoHost};
use patina_ir::build::{FnBuilder, l};
use patina_ir::lower::flat;
use patina_ir::{Expr, MemTy, Module, ValTy};
use patina_manifold::codec;
use patina_sema::Ty;

/// A motion holding every kind of value a motion may: numbers, quantities, bools,
/// enum cases, places, and structs, `?` and enums-with-values of those.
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
    home: Vec3? = none
    speed: speed
    leg: Leg
    other: Leg? = none
    stop: Stop
    then: Stop
    last: Stop
    turn: angle
    done: bool

    fn step(body: Body, input: StepInput) -> Step {
        return .end(.arrived)
    }
}

component Mover {
    fn go(p: Vec3) {
        entity.motion.start(Trek(
            steps: -7,
            gait: .fly,
            wanted: .run,
            target: p,
            speed: 3m/s,
            leg: Leg(reach: 2m, bent: true),
            other: Leg(reach: 0.5m, bent: false),
            stop: .at(p: p, n: 300),
            then: .after(t: 4s),
            last: .never,
            turn: 0rad,
            done: true,
        ))
    }
}
";

#[test]
fn the_step_entry_reads_back_what_the_start_wrote() {
    let c = compile(SRC);
    let mut w = World::new(&c);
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
    w.call("Mover.go", &[F64(1.5), F64(-2.0), F64(8.0)])
        .unwrap();
    let bytes = seen.borrow().clone();
    assert!(!bytes.is_empty(), "the motion started");

    // The backend's decoder for the struct, as a function of its own.
    let ty = Ty::Struct(c.prelude.strukt("Trek").expect("the struct").shape());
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
        "the decoder read exactly the bytes the start wrote"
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
    let p = [F64(1.5), F64(-2.0), F64(8.0)];
    let zero3 = [F64(0.0), F64(0.0), F64(0.0)];
    let mut want: Vec<Val> = vec![I64(-7), I32(2), I32(-1), I32(1), I32(1)];
    want.extend(p);
    want.push(I32(0));
    want.extend(zero3);
    want.extend([F64(3.0), F64(2.0), I32(1)]);
    // other: there, its reach and bent.
    want.extend([I32(1), F64(0.5), I32(0)]);
    // stop: case `at`, then `after`'s time (unused), then `at`'s place and count.
    want.extend([I32(2), F64(0.0)]);
    want.extend(p);
    want.push(I64(300));
    // then: case `after` with its time.
    want.extend([I32(1), F64(4.0)]);
    want.extend(zero3);
    want.push(I64(0));
    // last: case `never`.
    want.extend([I32(0), F64(0.0)]);
    want.extend(zero3);
    want.push(I64(0));
    want.extend([F64(0.0), I32(1)]);
    assert_eq!(got, want);
}
