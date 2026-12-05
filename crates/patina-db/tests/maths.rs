//! P7: `sin(angle)` is a maths function of the language, the engine's deterministic
//! `sin` on every host (the runtime's own port, `patina_ir::maths`; compared with
//! libm bit for bit in `patina-ir/tests/maths.rs`). It takes an angle, as the
//! decided example does (`sway = sin(swing)` of a `swing = 0deg`), and gives a plain
//! number; it checks in predicted code, where only deterministic maths may run.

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
