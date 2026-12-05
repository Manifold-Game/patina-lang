//! P7: `sin(angle)` is a maths function of the language, the engine's deterministic
//! `sin` on every host (the runtime's own port, `patina_ir::maths`; compared with
//! libm bit for bit in `patina-ir/tests/maths.rs`). It takes an angle, as the
//! decided example does (`sway = sin(swing)` of a `swing = 0deg`), and gives a plain
//! number; it checks in predicted code, where only deterministic maths may run.
//! `cos` and `tan` take an angle too; `asin`, `acos`, `atan` and `atan2(y, x)` give
//! one; `exp`, `ln`, `pow` and `sqrt` are of plain numbers, and refuse a quantity
//! (compared with libm in `patina-ir/tests/maths.rs` the same way).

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
        ("atan2(1m, 2m)", "atan2(x / 1m)"),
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
