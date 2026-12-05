//! The maths runtime [P7]: `sin`, run by the interpreter, is the engine's
//! deterministic `sin` (`manifold-det`'s, libm 0.2.16's) to the bit, over angles of
//! every size up to libm's medium reduction: the quarter-turn boundaries where libm
//! changes method, tiny and subnormal values, both signs, zeros, and a sweep of
//! generated values. NaN and the infinities give NaN. `cos`, `tan`, `asin`, `acos`,
//! `atan`, `atan2`, `exp`, `ln`, `pow` and `sqrt` are libm's to the bit the same way
//! (`cos` and `tan` below the large reduction, as `sin`; the rest everywhere: any
//! bit pattern at all, and the boundaries where libm changes method). A NaN is
//! any NaN: libm doesn't promise its payload, and neither do the hosts.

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
    // `sin`, its two kernels and its two reductions; not `cos` or `exp`.
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(!names.contains(&maths::COS.to_string()), "{names:?}");
}

/// Each named function brings what it calls and nothing more: `pow` its `scalbn`,
/// `atan2` its `atan`, `sqrt` nothing.
#[test]
fn each_function_brings_only_what_it_calls() {
    use patina_ir::ValTy;
    use patina_ir::build::{FnBuilder, l};
    let uses = |name: &str, args: usize| {
        let mut b = FnBuilder::new("Use.it", vec![ValTy::F64], vec![ValTy::F64]);
        let x = b.param(0);
        let r = b.call_fn(name, vec![l(x); args], &[ValTy::F64]);
        b.ret(vec![l(r[0])]);
        let mut names: Vec<String> = maths::used(&[b.finish()])
            .into_iter()
            .map(|f| f.name)
            .collect();
        names.sort();
        names
    };
    assert_eq!(uses(maths::SQRT, 1), [maths::SQRT]);
    assert_eq!(uses(maths::LN, 1), [maths::LN]);
    assert_eq!(uses(maths::ASIN, 1), [maths::ASIN]);
    assert_eq!(uses(maths::ATAN2, 2), [maths::ATAN, maths::ATAN2]);
    assert_eq!(uses(maths::POW, 2), [maths::POW, "patina.rt.scalbn"]);
    assert_eq!(uses(maths::EXP, 1), [maths::EXP, "patina.rt.scalbn"]);
    assert_eq!(
        uses(maths::TAN, 1).len(),
        4,
        "tan, k_tan and the two reductions"
    );
    assert_eq!(
        uses(maths::COS, 1).len(),
        5,
        "cos, both kernels, both reductions"
    );
    // Every function the module carries is one of these or what they call.
    for f in maths::functions() {
        assert!(f.name.starts_with("patina.rt."), "{}", f.name);
    }
}

/// `got` is `want`: the same bits, or both NaN.
fn agree(name: &str, args: &[f64], got: f64, want: f64) {
    if got.is_nan() && want.is_nan() {
        return;
    }
    assert_eq!(
        got.to_bits(),
        want.to_bits(),
        "{name}{args:?} [{:x?}]: {got:e}, libm {want:e}",
        args.iter().map(|a| a.to_bits()).collect::<Vec<_>>()
    );
}

fn one(m: &mut Machine<'_, NoHost>, name: &str, want: fn(f64) -> f64, x: f64) {
    let got = m.call(name, &[Val::F64(x)]).unwrap()[0].f64();
    agree(name, &[x], got, want(x));
}

fn two(m: &mut Machine<'_, NoHost>, name: &str, want: fn(f64, f64) -> f64, x: f64, y: f64) {
    let got = m.call(name, &[Val::F64(x), Val::F64(y)]).unwrap()[0].f64();
    agree(name, &[x, y], got, want(x, y));
}

/// Values of every scale, `2^lo` to `2^hi`, both signs.
fn scaled(next: &mut impl FnMut() -> u64, lo: i32, hi: i32) -> f64 {
    let r = next();
    let scale = (r % (hi - lo) as u64) as i32 + lo;
    let frac = (r >> 11) as f64 / (1u64 << 53) as f64;
    let x = frac * 2f64.powi(scale);
    if r & 1 == 0 { x } else { -x }
}

/// Zeros, ones, tiny and subnormal values, huge ones, the infinities and NaN, and
/// each of them a bit either side.
fn edges() -> Vec<f64> {
    let mut v = vec![
        0.0,
        5e-324,
        1e-310,
        2.2250738585072014e-308,
        1e-300,
        1e-20,
        1e-9,
        1e-5,
        0.1,
        0.25,
        0.4375,
        0.5,
        0.6875,
        0.75,
        0.975,
        1.0,
        1.1875,
        1.5,
        2.0,
        2.4375,
        3.0,
        10.0,
        39.0,
        66.0,
        100.0,
        700.0,
        708.0,
        709.782_712_893_384,
        710.0,
        745.133_219_101_941_1,
        746.0,
        1e20,
        1e300,
        f64::MAX,
        f64::INFINITY,
        f64::NAN,
        std::f64::consts::LN_2 / 2.0,
        std::f64::consts::LN_2 * 1.5,
        std::f64::consts::SQRT_2,
        std::f64::consts::FRAC_1_SQRT_2,
    ];
    for x in v.clone() {
        if x.is_finite() && x > 0.0 {
            v.push(f64::from_bits(x.to_bits() - 1));
            v.push(f64::from_bits(x.to_bits() + 1));
        }
    }
    for x in v.clone() {
        v.push(-x);
    }
    v
}

fn machine(module: &Module) -> Machine<'_, NoHost> {
    let mut m = Machine::new(module, NoHost);
    m.fuel = u64::MAX;
    m
}

#[test]
fn cos_and_tan_are_the_engines_to_the_bit() {
    let module = module();
    let mut m = machine(&module);
    let pi = std::f64::consts::PI;
    let mut picked = edges();
    picked.retain(|x| !x.is_finite() || x.abs() < 1.6e6);
    for k in 1..=40 {
        let q = f64::from(k) * pi / 2.0;
        picked.extend([
            q,
            f64::from_bits(q.to_bits() - 1),
            f64::from_bits(q.to_bits() + 1),
        ]);
        // π/4 multiples: where `tan` and `cos` change kernel.
        picked.push(f64::from(k) * pi / 4.0);
    }
    for d in -720..=720 {
        picked.push(f64::from(d) * pi / 180.0);
    }
    // 0.6744, where k_tan changes method.
    picked.push(f64::from_bits(0x3FE5_9428_0000_0000));
    picked.push(f64::from_bits(0x3FE5_9427_FFFF_FFFF));
    let mut next = stream(0xc05);
    for _ in 0..100_000 {
        let x = scaled(&mut next, -50, 14);
        if x.abs() < 1.6e6 {
            picked.push(x);
        }
    }
    for x in picked {
        for x in [x, -x] {
            one(&mut m, maths::COS, libm::cos, x);
            one(&mut m, maths::TAN, libm::tan, x);
        }
    }
}

#[test]
fn the_inverse_trig_is_the_engines_to_the_bit() {
    let module = module();
    let mut m = machine(&module);
    let mut picked = edges();
    let mut next = stream(0xa51);
    for _ in 0..60_000 {
        // Inside [-1, 1], where asin and acos have answers, at every scale.
        picked.push(scaled(&mut next, -60, 1));
        // Everywhere, by bit pattern: NaNs, infinities, subnormals and all.
        picked.push(f64::from_bits(next()));
    }
    for x in picked {
        one(&mut m, maths::ASIN, libm::asin, x);
        one(&mut m, maths::ACOS, libm::acos, x);
        one(&mut m, maths::ATAN, libm::atan, x);
    }
}

#[test]
fn atan2_is_the_engines_to_the_bit() {
    let module = module();
    let mut m = machine(&module);
    let edges = edges();
    for &y in &edges {
        for &x in &edges {
            two(&mut m, maths::ATAN2, libm::atan2, y, x);
        }
    }
    let mut next = stream(0xa72);
    for _ in 0..100_000 {
        let (y, x) = (scaled(&mut next, -80, 80), scaled(&mut next, -80, 80));
        two(&mut m, maths::ATAN2, libm::atan2, y, x);
        // Far apart: where atan2 takes its shortcuts.
        let far = scaled(&mut next, -1000, 1000);
        two(&mut m, maths::ATAN2, libm::atan2, y, far);
        two(&mut m, maths::ATAN2, libm::atan2, far, x);
        let (a, c) = (f64::from_bits(next()), f64::from_bits(next()));
        two(&mut m, maths::ATAN2, libm::atan2, a, c);
    }
}

#[test]
fn exp_ln_and_sqrt_are_the_engines_to_the_bit() {
    let module = module();
    let mut m = machine(&module);
    let mut picked = edges();
    let mut next = stream(0xe4b);
    for _ in 0..60_000 {
        // exp's whole range, and past it both ways.
        let r = next();
        picked.push((r >> 11) as f64 / (1u64 << 53) as f64 * 1600.0 - 800.0);
        picked.push(scaled(&mut next, -40, 11));
        // By bit pattern: ln's subnormals, negatives and NaNs.
        picked.push(f64::from_bits(next()));
    }
    for x in picked {
        one(&mut m, maths::EXP, libm::exp, x);
        one(&mut m, maths::LN, libm::log, x);
        one(&mut m, maths::SQRT, libm::sqrt, x);
    }
}

#[test]
fn pow_is_the_engines_to_the_bit() {
    let module = module();
    let mut m = machine(&module);
    let mut ys = edges();
    // Whole powers odd and even, halves, and powers past 2^31 and 2^64.
    for k in -12..=12 {
        ys.push(f64::from(k));
        ys.push(f64::from(k) + 0.5);
    }
    ys.extend([
        1e9,
        3e9,
        2147483649.0,
        4503599627370497.0,
        9007199254740993.0,
        1.8e19,
        1e30,
    ]);
    for y in ys.clone() {
        ys.push(-y);
    }
    let mut xs = edges();
    // Near one: where pow works out |1 - x| tiny.
    for k in 1..40 {
        xs.push(f64::from_bits(1.0f64.to_bits() + k * 1_000_003));
        xs.push(f64::from_bits(1.0f64.to_bits() - k * 1_000_003));
        xs.push(f64::from_bits(1.0f64.to_bits() - k));
    }
    for x in xs.clone() {
        xs.push(-x);
    }
    for &x in &xs {
        for &y in &ys {
            two(&mut m, maths::POW, libm::pow, x, y);
        }
    }
    let mut next = stream(0x90a);
    for _ in 0..100_000 {
        let x = scaled(&mut next, -30, 30);
        let y = scaled(&mut next, -10, 10);
        two(&mut m, maths::POW, libm::pow, x, y);
        // A negative base to a whole power.
        let k = (next() % 200) as f64 - 100.0;
        two(&mut m, maths::POW, libm::pow, -x.abs(), k);
        // Results near the overflow and underflow edges.
        let big = scaled(&mut next, -4, 11);
        two(&mut m, maths::POW, libm::pow, 2.0, big);
        two(&mut m, maths::POW, libm::pow, 0.75, big);
        let (a, c) = (f64::from_bits(next()), f64::from_bits(next()));
        two(&mut m, maths::POW, libm::pow, a, c);
    }
}
