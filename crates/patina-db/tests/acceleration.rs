//! An acceleration (P4 revised, 2026-12-01): a speed gained over a time, written
//! `9.8m/s/s` and kept in metres a second squared. A speed over a time is one, and one
//! for a time is a speed, so a steered motion can say how fast its keys push.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

#[test]
fn an_acceleration_is_kept_in_metres_a_second_squared() {
    use patina_sema::Ty;
    use patina_sema::items::quantity;
    let near = |text: &str, want: f64| {
        let (x, t) = quantity(text).unwrap_or_else(|| panic!("`{text}` is a quantity"));
        assert!((x - want).abs() < 1e-12, "`{text}` is {x}, not {want}");
        assert_eq!(t, Ty::Acceleration, "`{text}`");
    };
    near("9.8m/s/s", 9.8);
    near("100cm/s/s", 1.0);
    near("3600m/min/min", 1.0);
    near("60m/s/min", 1.0);
    // A speed is still a speed.
    assert_eq!(quantity("18m/s"), Some((18.0, Ty::Speed)));
    assert_eq!(quantity("1m/s/t"), None);
}

#[test]
fn an_acceleration_glues_to_its_number() {
    use patina_syntax::SyntaxKind;
    use patina_syntax::lex::lex;
    let k: Vec<(SyntaxKind, String)> = lex("9.8m/s/s 18m/s/x 4m/s")
        .into_iter()
        .filter(|t| !matches!(t.kind, SyntaxKind::Whitespace))
        .map(|t| (t.kind, t.text))
        .collect();
    assert_eq!(k[0], (SyntaxKind::Quantity, "9.8m/s/s".into()));
    // A speed divided by a name stays a division.
    assert_eq!(k[1], (SyntaxKind::Quantity, "18m/s".into()));
    assert_eq!(k[2].1, "/");
    assert_eq!(k[3].1, "x");
    assert_eq!(k[4], (SyntaxKind::Quantity, "4m/s".into()));
}

const PUSH: &str = "component Push {
    var out = 0.0

    on use(other) {
        let g = 9.8m/s/s
        let gained: speed = g * 2s
        let a: acceleration = 10m/s / 4s
        let took: time = 5m/s / a
        out = gained / 1m/s + a / 1m/s/s * 100 + took / 1s * 10000
    }
}
";

/// 9.8 m/s² for 2 s is 19.6 m/s; 10 m/s over 4 s is 2.5 m/s²; 5 m/s at 2.5 m/s²
/// takes 2 s.
#[test]
fn an_acceleration_for_a_time_is_a_speed() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", PUSH)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("push")), Bytes::default().float(0.0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Push", "use", (4, 40), (5, 50)).unwrap();
    let got = run.host().parts[&(4, part("push"))].clone();
    let want = Bytes::default().float(19.6 + 250.0 + 20000.0).done();
    assert_eq!(got, want);
}

#[test]
fn an_acceleration_and_a_speed_do_not_add() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Bad {\n    var out = 0m/s\n    on use(other) { out = 1m/s + 2m/s/s }\n}\n",
        )],
    );
    let (_, words) = first_error(&b);
    assert!(words.contains("acceleration"), "{words}");
}
