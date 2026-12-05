//! The maths runtime [P7]: `sin`, run by the interpreter, is the engine's
//! deterministic `sin` (`manifold-det`'s, libm 0.2.16's) to the bit, over angles of
//! every size up to libm's medium reduction: the quarter-turn boundaries where libm
//! changes method, tiny and subnormal values, both signs, zeros, and a sweep of
//! generated values. NaN and the infinities give NaN.

use patina_interp::{Machine, NoHost, Val};
use patina_ir::{Module, maths};

fn module() -> Module {
    Module {
        functions: maths::functions(),
        ..Module::default()
    }
}

fn sin(m: &mut Machine<'_, NoHost>, x: f64) -> f64 {
    m.call(maths::SIN, &[Val::F64(x)]).unwrap()[0].f64()
}

/// A deterministic stream of 64-bit values (splitmix64).
fn stream(mut s: u64) -> impl FnMut() -> u64 {
    move || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

fn same(m: &mut Machine<'_, NoHost>, x: f64) {
    let got = sin(m, x);
    let want = libm::sin(x);
    assert_eq!(
        got.to_bits(),
        want.to_bits(),
        "sin({x:e}) [{:#x}]: {got:e}, libm {want:e}",
        x.to_bits()
    );
}

#[test]
fn sin_is_the_engines_to_the_bit() {
    let module = module();
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    let pi = std::f64::consts::PI;
    let mut picked = vec![
        0.0,
        -0.0,
        1e-300,
        5e-324,
        1e-9,
        1.0,
        0.5,
        2.0,
        3.0,
        10.0,
        100.0,
        12345.678,
        1.0e6,
        1.6e6,
        f64::from_bits(0x4009_21fb_000f_d5dd),
    ];
    // Every quarter turn up to 40, and the values either side of each: where libm
    // changes method and where the reduction cancels.
    for k in 1..=40 {
        let q = f64::from(k) * pi / 2.0;
        for x in [
            q,
            f64::from_bits(q.to_bits() - 1),
            f64::from_bits(q.to_bits() + 1),
        ] {
            picked.push(x);
        }
    }
    // The degrees a mod writes: whole degrees, converted as `deg` converts them.
    for d in -720..=720 {
        picked.push(f64::from(d) * pi / 180.0);
    }
    for x in picked {
        same(&mut m, x);
        same(&mut m, -x);
    }
    // Generated values of every scale below libm's large reduction (2^20·π/2).
    let mut next = stream(0x5eed);
    for _ in 0..200_000 {
        let r = next();
        let scale = (r % 64) as i32 - 50;
        let frac = (r >> 11) as f64 / (1u64 << 53) as f64;
        let x = frac * 2f64.powi(scale);
        if x.abs() < 1.6e6 {
            same(&mut m, x);
            same(&mut m, -x);
        }
    }
}

#[test]
fn sin_of_nan_or_infinity_is_nan() {
    let module = module();
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(sin(&mut m, x).is_nan(), "sin({x})");
    }
}

/// Past libm's medium reduction the answer is still a sine, close to libm's, and
/// the same on every host (it is all `+`, `-`, `*`), though not libm's bits.
#[test]
fn a_huge_angle_still_has_a_sine() {
    let module = module();
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    for x in [2.0e6, 1.0e7, 123_456_789.0] {
        let got = sin(&mut m, x);
        assert!(got.abs() <= 1.0, "sin({x}) = {got}");
        assert_eq!(got.to_bits(), sin(&mut m, x).to_bits());
    }
}

/// A module calls only the maths it uses: none at all for none, and `sin` brings
/// its kernels and its reduction.
#[test]
fn a_module_carries_only_the_maths_it_calls() {
    use patina_ir::ValTy;
    use patina_ir::build::{FnBuilder, l};
    assert!(maths::used(&[]).is_empty());
    let mut b = FnBuilder::new("Sway.use", vec![ValTy::F64], vec![ValTy::F64]);
    let x = b.param(0);
    // Inside an `if`, as a handler's code would have it.
    b.if_(patina_ir::Operand::I32(1), |b| {
        let s = b.call_fn(maths::SIN, vec![l(x)], &[ValTy::F64]);
        b.ret(vec![l(s[0])]);
    });
    b.ret(vec![l(x)]);
    let caller = b.finish();
    let names: Vec<String> = maths::used(&[caller]).into_iter().map(|f| f.name).collect();
    assert!(names.contains(&maths::SIN.to_string()), "{names:?}");
    assert_eq!(names.len(), maths::functions().len(), "{names:?}");
}
