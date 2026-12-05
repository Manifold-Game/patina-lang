//! P7: `sin(angle)` is a maths function of the language, the engine's deterministic
//! `sin` on every host (the runtime's own port, `patina_ir::maths`; compared with
//! libm bit for bit in `patina-ir/tests/maths.rs`). It takes an angle, as the
//! decided example does (`sway = sin(swing)` of a `swing = 0deg`), and gives a plain
//! number; it checks in predicted code, where only deterministic maths may run.
//! `cos` and `tan` take an angle too; `asin`, `acos`, `atan` and `atan2(y, x)` give
//! one; `exp`, `ln`, `pow` and `sqrt` are of plain numbers, and refuse a quantity
//! (compared with libm in `patina-ir/tests/maths.rs` the same way). Two take
//! quantities [the owner's decision, 2026-12-05]: `atan2` two values of one unit, and
//! `sqrt` a squared one (`d * d`), giving its kind; each the same bits as the runtime's
//! port of the values as kept.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const SWAY: &str = "component Sway {
    var out = 0.0

    on use(other) {
        let swing = 30deg
        out = sin(swing) * 1000 + sin(90deg) * 10 + sin(0) + sin(-0.5turn)
    }
}
";

/// sin 30° is a half, sin 90° is one, sin 0 is zero and sin −180° is next to zero.
#[test]
fn sin_of_an_angle_is_a_number() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", SWAY)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("sway")), Bytes::default().float(0.0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Sway", "use", (4, 40), (5, 50)).unwrap();
    let got = run.host().parts[&(4, part("sway"))].clone();
    let x = f64::from_le_bytes(got[..8].try_into().unwrap());
    assert!((x - 510.0).abs() < 1e-9, "{x}, not 510");
}

#[test]
fn sin_runs_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let _ = linked(build(
        &backend,
        &[(
            "mod.pta",
            "component Staff {
    sync var sway = 0.0
    sync var swing = 0deg

    predicted on press(@game:cast) {
        swing += 15deg
        sway = sin(swing)
    }
}
",
        )],
    ));
}

#[test]
fn sin_of_a_plain_number_is_refused() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var out = 0.0\n    on use(other) { out = sin(1.5) }\n}\n",
        )],
    );
    let (code, words) = first_error(&b);
    assert_eq!(code, "P0324", "{words}");
    assert!(words.contains("must be an angle"), "{words}");
}

#[test]
fn sin_takes_one_angle() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var out = 0.0\n    on use(other) { out = sin(1deg, 2deg) }\n}\n",
        )],
    );
    let (code, words) = first_error(&b);
    assert_eq!(code, "P0216", "{words}");
    assert!(words.contains("one angle"), "{words}");
}

/// Each maths function, run in the mod: angles in where it wants them, angles out
/// where it gives them, plain numbers in and out for the rest.
const ALL: &str = "component Trig {
    var cosine = 0.0
    var tangent = 0.0
    var arcsine = 0deg
    var arccosine = 0deg
    var arctangent = 0deg
    var bearing = 0deg
    var grown = 0.0
    var logged = 0.0
    var power = 0.0
    var root = 0.0

    on use(other) {
        let n = 2
        cosine = cos(60deg)
        tangent = tan(45deg)
        arcsine = asin(0.5)
        arccosine = acos(0)
        arctangent = atan(1)
        bearing = atan2(-1.0, -1.0)
        grown = exp(1.0)
        logged = ln(exp(2.5))
        power = pow(n, 10)
        root = sqrt(n * 8)
    }
}
";

#[test]
fn each_maths_function_runs_with_its_units() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", ALL)]));
    // The module the engine runs validates: the runtime's bit casts are wasm's own.
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    let names = [
        "cosine",
        "tangent",
        "arcsine",
        "arccosine",
        "arctangent",
        "bearing",
        "grown",
        "logged",
        "power",
        "root",
    ];
    // The component's vars are one part, in order.
    let mut h = Scripted::new();
    let mut bytes = Bytes::default();
    for _ in names {
        bytes = bytes.float(0.0);
    }
    h.parts.insert((4, part("trig")), bytes.done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Trig", "use", (4, 40), (5, 50)).unwrap();
    let got = run.host().parts[&(4, part("trig"))].clone();
    let read = |n: &str| {
        let i = names.iter().position(|m| *m == n).unwrap() * 8;
        f64::from_le_bytes(got[i..i + 8].try_into().unwrap())
    };
    let pi = std::f64::consts::PI;
    // Close to the answers (the bits are libm's: `patina-ir/tests/maths.rs`).
    let near = |n: &str, want: f64| {
        let got = read(n);
        assert!((got - want).abs() < 1e-15, "{n}: {got}, not {want}");
    };
    near("cosine", 0.5);
    near("tangent", 1.0);
    // Angles are kept in radians.
    near("arcsine", pi / 6.0);
    near("arccosine", pi / 2.0);
    near("arctangent", pi / 4.0);
    near("bearing", -0.75 * pi);
    near("grown", std::f64::consts::E);
    assert_eq!(read("logged"), 2.5);
    assert_eq!(read("power"), 1024.0);
    assert_eq!(read("root"), 4.0);
}

#[test]
fn the_maths_runs_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let _ = linked(build(
        &backend,
        &[(
            "mod.pta",
            "component Orbit {
    sync var reach = 0.0
    sync var heading = 0deg

    predicted on press(@game:cast) {
        heading = atan2(3.0, 4.0) + acos(0.5)
        reach = sqrt(pow(3.0, 2) + pow(4.0, 2)) * exp(0) + ln(1) + cos(heading) * tan(0)
    }
}
",
        )],
    ));
}

/// An angle a mod wants from `asin` is an angle: a plain number won't take it.
#[test]
fn an_inverse_gives_an_angle_not_a_number() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {
    var out = 0.0
    on use(other) { out = asin(0.5) }
}
",
        )],
    );
    let (code, words) = first_error(&b);
    assert_eq!(code, "P0301", "{words}");
    assert!(words.contains("this is an angle"), "{words}");
}

/// `sqrt`, `pow`, `exp`, `ln` and the inverse trig take plain numbers: a quantity is
/// made plain by dividing by its unit, as `round`'s is.
#[test]
fn a_quantity_is_made_plain_first() {
    let Some(backend) = backend() else { return };
    for (call, unit) in [
        ("sqrt(4m)", "sqrt(x / 1m)"),
        ("pow(2s, 2)", "pow(x / 1s)"),
        ("exp(1, 2)", ""),
        ("exp(1m * 1m)", "exp(x / (1m * 1m))"),
        ("round(2s * 2s)", "round(x / (1s * 1s))"),
        ("asin(30deg)", "asin(x / 1deg)"),
        ("ln(5m/s)", "ln(x / 1m/s)"),
    ] {
        let b = build(
            &backend,
            &[(
                "mod.pta",
                &format!(
                    "component Bad {{
    var out = 0.0
    on use(other) {{ let x = {call} }}
}}
"
                ),
            )],
        );
        let (code, words) = first_error(&b);
        if unit.is_empty() {
            assert_eq!(code, "P0216", "{call}: {words}");
            assert!(words.contains("takes one number"), "{call}: {words}");
        } else {
            assert_eq!(code, "P0217", "{call}: {words}");
            assert!(words.contains("takes a plain number"), "{call}: {words}");
            let helped = b
                .diagnostics
                .iter()
                .any(|d| d.help.as_deref().is_some_and(|h| h.contains(unit)));
            assert!(helped, "{call}: no help naming `{unit}`");
        }
    }
}

#[test]
fn cos_takes_one_angle_and_pow_two_numbers() {
    let Some(backend) = backend() else { return };
    for (call, says) in [
        ("cos(1.5)", "P0324"),
        ("cos(1deg, 2deg)", "P0216"),
        ("pow(2.0)", "P0216"),
        ("atan2(1.0)", "P0216"),
    ] {
        let b = build(
            &backend,
            &[(
                "mod.pta",
                &format!(
                    "component Bad {{
    var out = 0.0
    on use(other) {{ out = {call} }}
}}
"
                ),
            )],
        );
        let (code, words) = first_error(&b);
        assert_eq!(code, says, "{call}: {words}");
    }
}

/// The runtime's own port of `name` (libm's to the bit: `patina-ir/tests/maths.rs`),
/// run on `args`.
fn engine(name: &str, args: &[f64]) -> f64 {
    let module = patina_ir::Module {
        functions: patina_ir::maths::functions(),
        ..patina_ir::Module::default()
    };
    let mut m = patina_interp::Machine::new(&module, patina_interp::NoHost);
    m.fuel = u64::MAX;
    let args: Vec<patina_interp::Val> = args.iter().map(|x| patina_interp::Val::F64(*x)).collect();
    m.call(name, &args).unwrap()[0].f64()
}

/// Runs `Compass.use` of `src`, whose vars are `names`, each a float underneath, and
/// reads them back.
fn run_floats(src: &str, component: &str, part_name: &str, names: &[&str]) -> Vec<f64> {
    let backend = backend().expect("the engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    let mut h = Scripted::new();
    let mut bytes = Bytes::default();
    for _ in names {
        bytes = bytes.float(0.0);
    }
    h.parts.insert((4, part(part_name)), bytes.done());
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    let got = run.host().parts[&(4, part(part_name))].clone();
    (0..names.len())
        .map(|i| f64::from_le_bytes(got[i * 8..i * 8 + 8].try_into().unwrap()))
        .collect()
}

/// `atan2(y, x)` of two values of one unit is the angle of the point, the engine's
/// `atan2` of the values as kept (metres, metres a second), to the bit; a bare `0`
/// takes the other's unit [the owner's decision, 2026-12-05].
#[test]
fn atan2_takes_two_values_of_one_unit() {
    if backend().is_none() {
        return;
    }
    let names = ["bearing", "slope", "level", "plain"];
    let got = run_floats(
        "component Compass {
    var bearing = 0deg
    var slope = 0deg
    var level = 0deg
    var plain = 0deg

    on use(other) {
        let dx = -1m
        let dz = -1m
        bearing = atan2(dz, dx)
        slope = atan2(3m/s, 4m/s)
        level = atan2(0, 2m)
        plain = atan2(3, 4.0)
    }
}
",
        "Compass",
        "compass",
        &names,
    );
    let atan2 = |y: f64, x: f64| engine(patina_ir::maths::ATAN2, &[y, x]);
    assert_eq!(got[0].to_bits(), atan2(-1.0, -1.0).to_bits(), "bearing");
    assert_eq!(got[1].to_bits(), atan2(3.0, 4.0).to_bits(), "slope");
    assert_eq!(got[2].to_bits(), atan2(0.0, 2.0).to_bits(), "level");
    assert_eq!(got[3].to_bits(), atan2(3.0, 4.0).to_bits(), "plain");
    assert!(
        (got[0] + 0.75 * std::f64::consts::PI).abs() < 1e-15,
        "{}",
        got[0]
    );
}

/// A quantity times its own kind is squared; `sqrt` of one is its kind, the engine's
/// `sqrt` of the value as kept. A squared quantity adds, compares (a bare `0` too) and
/// scales as its kind does, over its kind is its kind, and over its own kind a plain
/// number [the owner's decision, 2026-12-05].
#[test]
fn sqrt_of_a_squared_quantity_is_its_kind() {
    if backend().is_none() {
        return;
    }
    let names = ["reach", "lasted", "ratio", "back", "rooted"];
    let got = run_floats(
        "component Tape {
    var reach = 0m
    var lasted = 0s
    var ratio = 0.0
    var back = 0m
    var rooted = 0m

    on use(other) {
        let a = 3m
        let b = 4m
        let area = a * a + b * b
        reach = sqrt(area)
        lasted = sqrt(2s * 8s)
        ratio = area / (1m * 1m)
        if area < 30m * 1m && area > 0 {
            ratio += 100
        }
        back = area / b
        rooted = sqrt(area * 2 - 1m * 1m) + 0m
    }
}
",
        "Tape",
        "tape",
        &names,
    );
    let sqrt = |x: f64| engine(patina_ir::maths::SQRT, &[x]);
    assert_eq!(got[0], 5.0, "reach");
    assert_eq!(got[1], 4.0, "lasted");
    assert_eq!(got[2], 125.0, "ratio");
    assert_eq!(got[3], 6.25, "back");
    assert_eq!(got[4].to_bits(), sqrt(49.0).to_bits(), "rooted");
    assert_eq!(got[4], 7.0, "rooted");
}

/// The maths of quantities runs in predicted code, where only the engine's
/// deterministic maths may.
#[test]
fn quantities_go_through_the_maths_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let _ = linked(build(
        &backend,
        &[(
            "mod.pta",
            "component Sight {
    sync var heading = 0deg
    sync var reach = 0m

    predicted on press(@game:cast) {
        let dx = 3m
        let dz = 4m
        heading = atan2(dz, dx)
        reach = sqrt(dx * dx + dz * dz)
    }
}
",
        )],
    ));
}

/// `atan2` of two different units is P0311, as `min` of two is; a number written
/// without its unit beside a quantity is offered it (P0324); `sqrt` of a quantity that
/// isn't squared, and the other functions of a squared one, are P0217; what `sqrt`
/// gives of a squared distance is a distance, no plain number.
#[test]
fn atan2_of_two_units_or_sqrt_of_one_unsquared_is_refused() {
    let Some(backend) = backend() else { return };
    for (body, code, says) in [
        ("let x = atan2(1m, 2s)", "P0311", "two values of one unit"),
        (
            "let d = 2m\n        let k = 1.5\n        let x = atan2(k, d)",
            "P0311",
            "a float and a distance",
        ),
        (
            "let x = atan2(1.5, 2m)",
            "P0324",
            "first value must be a distance",
        ),
        ("let x = atan2(1m, 2)", "P0324", "must be a distance"),
        (
            "let x = atan2(1m * 1m, 2m)",
            "P0311",
            "a squared distance and a distance",
        ),
        (
            "let x = sqrt(4m)",
            "P0217",
            "a plain number or a squared quantity",
        ),
        ("let x = ln(2m * 2m)", "P0217", "this is a squared distance"),
        ("out = sqrt(2m * 2m)", "P0301", "this is a distance"),
        ("let x = 2m * 2s * 2m", "P0311", ""),
        ("let x = atan2(true, 1.0)", "P0301", "must be a float"),
    ] {
        let b = build(
            &backend,
            &[(
                "mod.pta",
                &format!(
                    "component Bad {{
    var out = 0.0
    on use(other) {{
        {body}
    }}
}}
"
                ),
            )],
        );
        let (got, words) = first_error(&b);
        assert_eq!(got, code, "{body}: {words}");
        assert!(words.contains(says), "{body}: {words}");
    }
    // The help for an unsquared root names both ways out.
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var out = 0.0\n    on use(other) { let x = sqrt(4m) }\n}\n",
        )],
    );
    let helped = b.diagnostics.iter().any(|d| {
        d.help
            .as_deref()
            .is_some_and(|h| h.contains("sqrt(dx * dx + dz * dz)") && h.contains("sqrt(x / 1m)"))
    });
    assert!(helped, "{:?}", b.diagnostics);
}
