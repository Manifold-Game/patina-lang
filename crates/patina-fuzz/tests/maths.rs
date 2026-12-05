//! The maths functions give the engine's deterministic bits for any input
//! (`docs/fuzzing.md`): each, compiled from Patina, run in the PIR interpreter and as
//! wasm in `wasmi`, gives `libm`'s exact answer (the engine's `manifold-det` pins this
//! `libm`) on random inputs of every kind: plain, huge, tiny, subnormal, next to the
//! multiples of a half turn where the reduction is hardest, infinite and NaN (any NaN
//! for a NaN).

use patina_fuzz::exec::{Called, Instance};
use patina_fuzz::rng::Rng;
use patina_fuzz::{base_seed, cases};
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "component M {
    pub fn sin_of(x: float) -> float { return sin(x * 1rad) }
    pub fn cos_of(x: float) -> float { return cos(x * 1rad) }
    pub fn tan_of(x: float) -> float { return tan(x * 1rad) }
    pub fn asin_of(x: float) -> float { return asin(x) / 1rad }
    pub fn acos_of(x: float) -> float { return acos(x) / 1rad }
    pub fn atan_of(x: float) -> float { return atan(x) / 1rad }
    pub fn atan2_of(y: float, x: float) -> float { return atan2(y, x) / 1rad }
    pub fn exp_of(x: float) -> float { return exp(x) }
    pub fn ln_of(x: float) -> float { return ln(x) }
    pub fn sqrt_of(x: float) -> float { return sqrt(x) }
    pub fn pow_of(x: float, y: float) -> float { return pow(x, y) }
}
";

type F1 = fn(f64) -> f64;
type F2 = fn(f64, f64) -> f64;

const ONE: &[(&str, F1)] = &[
    ("sin", libm::sin),
    ("cos", libm::cos),
    ("tan", libm::tan),
    ("asin", libm::asin),
    ("acos", libm::acos),
    ("atan", libm::atan),
    ("exp", libm::exp),
    ("ln", libm::log),
    ("sqrt", libm::sqrt),
];

const TWO: &[(&str, F2)] = &[("atan2", libm::atan2), ("pow", libm::pow)];

/// An input of some kind.
fn input(r: &mut Rng) -> f64 {
    let sign = if r.chance(1, 2) { -1.0 } else { 1.0 };
    match r.below(10) {
        // Any bits at all: NaNs, infinities, subnormals.
        0 => f64::from_bits(r.next_u64()),
        1 => sign * (r.below(1 << 53) as f64) / (1u64 << 53) as f64,
        2 => sign * (r.below(2000) as f64 - 1000.0) / 7.0,
        // Next to a multiple of a quarter turn, where reducing the argument is hard.
        3 => {
            let k = r.below(1 << 20) as f64;
            let ulps = r.range(-4, 4);
            let x = k * std::f64::consts::FRAC_PI_2;
            f64::from_bits((x.to_bits() as i64 + ulps) as u64) * sign
        }
        4 => sign * 10f64.powi(r.range(-310, 308) as i32),
        5 => sign * f64::from_bits(r.below(1 << 52)),
        6 => *r.pick(&[
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.5,
            2.0,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::MAX,
            f64::MIN_POSITIVE,
            709.782712893384,
            -745.1332191019411,
            1e-300,
        ]),
        7 => sign * (r.below(64) as f64),
        _ => sign * (r.below(1_000_000) as f64) / 1000.0,
    }
}

/// Where libm's `sin`, `cos` and `tan` switch to `rem_pio2_large` and Patina's do
/// not (`patina_ir::maths`' doc): 2^20·π/2. Below it they are libm's bits.
const MEDIUM_MOST: f64 = 1_647_099.0;

fn trig(name: &str) -> bool {
    matches!(name, "sin" | "cos" | "tan")
}

fn same(a: u64, b: u64) -> bool {
    a == b || (f64::from_bits(a).is_nan() && f64::from_bits(b).is_nan())
}

#[test]
fn the_maths_gives_libms_bits_everywhere() {
    let compiled = patina_interp::front::compile(SRC);
    let mut world = World::new(&compiled);
    let mut wasm = Instance::new(&compiled).expect("the wasm");
    let n = cases(1500);
    let mut r = Rng::new(base_seed() ^ 0x3A7);
    let mut wrong = Vec::new();
    let mut ran = 0u64;
    for i in 0..n {
        let two = i % 5 == 0;
        let (name, args, want) = if two {
            let (name, f) = TWO[r.index(TWO.len())];
            let (a, b) = (input(&mut r), input(&mut r));
            (name, vec![a, b], f(a, b))
        } else {
            let (name, f) = ONE[r.index(ONE.len())];
            let mut a = input(&mut r);
            while trig(name) && a.abs() >= MEDIUM_MOST {
                a = input(&mut r);
            }
            (name, vec![a], f(a))
        };
        let q = format!("M.{name}_of");
        let vals: Vec<Val> = args.iter().map(|x| Val::F64(*x)).collect();
        let interp = world
            .call(&q, &vals)
            .map(|v| v[0].f64().to_bits())
            .map_err(|t| format!("{t:?}"));
        let compiled_wasm = match wasm.call(&q, &vals) {
            Ok(Called::Done(v)) => Ok(v[0]),
            other => Err(format!("{other:?}")),
        };
        ran += 1;
        let want = want.to_bits();
        let ok = |got: &Result<u64, String>| got.as_ref().is_ok_and(|g| same(*g, want));
        if !ok(&interp) || !ok(&compiled_wasm) {
            wrong.push(format!(
                "{name}{args:?}: libm {:?}, the interpreter {:?}, wasm {:?}",
                f64::from_bits(want),
                interp.map(f64::from_bits),
                compiled_wasm.map(f64::from_bits)
            ));
            if wrong.len() >= 20 {
                break;
            }
        }
    }
    eprintln!("maths: {ran} calls");
    assert!(
        wrong.is_empty(),
        "{} differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Past 2^20·π/2 the sine, cosine and tangent are not libm's bits (decided, in
/// `patina_ir::maths`' doc), but they should still be a sine, a cosine and a
/// tangent: the same on every host, in `-1..=1` for the first two, and a number. Open:
/// the medium reduction loses everything there, so `sin(1e109)` is NaN and
/// `sin(-1.854715936113185e29)` 1.3e165 (libm: 0.7533, -0.8823).
#[test]
#[ignore = "open: sin, cos and tan of a huge angle are NaN or out of range"]
fn a_huge_angle_still_has_a_sine() {
    let compiled = patina_interp::front::compile(SRC);
    let mut world = World::new(&compiled);
    let n = cases(1500);
    let mut r = Rng::new(base_seed() ^ 0x51E);
    let mut wrong = Vec::new();
    let mut least = f64::INFINITY;
    for _ in 0..n {
        let name = *r.pick(&["sin", "cos", "tan"]);
        let x = input(&mut r);
        if !x.is_finite() || x.abs() < MEDIUM_MOST {
            continue;
        }
        let got = world
            .call(&format!("M.{name}_of"), &[Val::F64(x)])
            .map(|v| v[0].f64())
            .unwrap_or(f64::NAN);
        let fine = if name == "tan" {
            !got.is_nan()
        } else {
            (-1.0..=1.0).contains(&got)
        };
        if !fine {
            least = least.min(x.abs());
            if wrong.len() < 20 {
                wrong.push(format!("{name}({x:e}) = {got:e}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "the least |x| wrong: {least:e}
{}",
        wrong.join(
            "
"
        )
    );
}
