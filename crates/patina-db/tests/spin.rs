//! A spin (D10): an angle over a time, written `180deg/s` or `0.5turn/s` and kept in
//! radians a second. An angle over a time is one, one for a time is an angle, and an
//! angle over one is a time: units combine into rates by division.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

#[test]
fn a_spin_is_kept_in_radians_a_second() {
    use patina_sema::Ty;
    use patina_sema::items::quantity;
    let near = |text: &str, want: f64| {
        let (x, t) = quantity(text).unwrap_or_else(|| panic!("`{text}` is a quantity"));
        assert!((x - want).abs() < 1e-12, "`{text}` is {x}, not {want}");
        assert_eq!(t, Ty::Spin, "`{text}`");
    };
    let pi = std::f64::consts::PI;
    near("180deg/s", pi);
    near("0.5turn/s", pi);
    near("2rad/s", 2.0);
    near("60turn/min", 2.0 * pi);
    near("90deg/ms", pi / 2.0 * 1000.0);
    // An angle is still an angle, to the bit it was before.
    assert_eq!(quantity("90deg"), Some((90.0 * pi / 180.0, Ty::Angle)));
    assert_eq!(
        quantity("0.25turn"),
        Some((0.25 * std::f64::consts::TAU, Ty::Angle))
    );
    // Ticks are the world's: no constant holds one.
    assert_eq!(quantity("2deg/t"), None);
}

#[test]
fn a_spin_glues_to_its_number() {
    use patina_syntax::SyntaxKind;
    use patina_syntax::lex::lex;
    let k: Vec<(SyntaxKind, String)> = lex("180deg/s 0.5turn/s")
        .into_iter()
        .filter(|t| !matches!(t.kind, SyntaxKind::Whitespace))
        .map(|t| (t.kind, t.text))
        .collect();
    assert_eq!(k[0], (SyntaxKind::Quantity, "180deg/s".into()));
    assert_eq!(k[1], (SyntaxKind::Quantity, "0.5turn/s".into()));
}

const SWING: &str = "component Swing {
    var out = 0.0

    on use(other) {
        let spin = 180deg/s
        let turned: angle = spin * 0.5s
        let back = 90deg / 2s
        let took: time = 90deg / spin
        out = turned / 1deg + back / 1deg/s * 1000 + took / 1s * 1000000
    }
}
";

/// 180 deg/s for 0.5 s is 90 deg; 90 deg over 2 s is 45 deg/s; 90 deg at 180 deg/s
/// takes 0.5 s.
#[test]
fn a_spin_for_a_time_is_an_angle() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", SWING)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("swing")), Bytes::default().float(0.0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Swing", "use", (4, 40), (5, 50)).unwrap();
    let got = run.host().parts[&(4, part("swing"))].clone();
    let x = f64::from_le_bytes(got[..8].try_into().unwrap());
    let want = 90.0 + 45_000.0 + 500_000.0;
    assert!((x - want).abs() < 1e-6, "{x}, not {want}");
}

#[test]
fn a_spin_and_an_angle_do_not_add() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var out = 0deg\n    on use(other) { out = 1deg + 2deg/s }\n}\n",
        )],
    );
    let (code, words) = first_error(&b);
    assert_eq!(code, "P0311", "{words}");
    assert!(words.contains("spin"), "{words}");
}

#[test]
fn a_spin_in_text_is_made_a_number_first() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var shown = \"\"\n    on use(other) {\n        let s = 90deg/s\n        shown = \"{s}\"\n    }\n}\n",
        )],
    );
    let (code, _) = first_error(&b);
    assert_eq!(code, "P0328");
}

/// `spin` is the type's written name: a var, a parameter, a result and a struct's field
/// say it, and a spin is what each holds [D10; the owner's decision, 2026-12-04]. An
/// angle where a spin is wanted is refused.
const TURNTABLE: &str = "struct Wheel {
    rate: spin
}

component Turntable {
    var rate: spin = 0
    var out = 0.0

    fn faster(by: spin) -> spin => rate + by

    on use(other) {
        let w = Wheel(rate: 90deg/s)
        rate = faster(by: w.rate)
        let half: spin = rate / 2
        out = half * 2s / 1deg
    }
}
";

#[test]
fn a_spin_is_written_spin() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", TURNTABLE)]));
    let mut h = Scripted::new();
    h.parts.insert(
        (4, part("turntable")),
        Bytes::default().float(0.0).float(0.0).done(),
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("Turntable", "use", (4, 40), (5, 50)).unwrap();
    let got = run.host().parts[&(4, part("turntable"))].clone();
    let rate = f64::from_le_bytes(got[..8].try_into().unwrap());
    let out = f64::from_le_bytes(got[8..16].try_into().unwrap());
    assert!((rate - std::f64::consts::FRAC_PI_2).abs() < 1e-12, "{rate}");
    assert!((out - 90.0).abs() < 1e-9, "{out}");
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var rate: spin = 0\n    on use(other) { rate = 90deg }\n}\n",
        )],
    );
    let (_, words) = first_error(&b);
    assert!(words.contains("spin"), "{words}");
}
