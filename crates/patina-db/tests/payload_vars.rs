//! A component var holding an enum whose cases carry values [A9; the owner's
//! decision, 2026-12-05]: saved and synced as its case, then that case's values, as
//! one that may be missing is without its tag. It starts at a case written out that
//! carries nothing, or at its first case when no starting value is written and that
//! case carries nothing. The engine knows it as an enum with each case's fields, so a
//! screen shows it by its case's name with its values (the engine's binding, proved
//! in `e2e/manifold/tests/r7_answers.rs`). Run against a scripted host; fails without
//! an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const CLOCK: &str = "enum Phase {
    idle
    running(left: int, at: Vec3)
    done(after: time)
}

component Clock {
    sync var phase = Phase.idle
    var other: Phase

    on use(by) {
        match phase {
            .idle => { phase = .running(3, at: 2.0 * .up) }
            .running(left, at) => {
                if left == 1 {
                    phase = .done(after: 3s)
                } else {
                    phase = .running(left - 1, at: at)
                }
            }
            .done(after) => { phase = .idle }
        }
        other = phase
    }
}
";

fn errors(src: &str) -> Vec<(&'static str, String)> {
    let Some(backend) = backend() else {
        return vec![];
    };
    build(&backend, &[("mod.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// The clock's public part: `phase` as its case and that case's values.
fn idle() -> Vec<u8> {
    Bytes::default().uint(0).done()
}

fn running(left: i64, y: f64) -> Vec<u8> {
    Bytes::default()
        .uint(1)
        .int(left)
        .float(0.0)
        .float(y)
        .float(0.0)
        .done()
}

fn done(after: f64) -> Vec<u8> {
    Bytes::default().uint(2).float(after).done()
}

/// One use of the clock on entity 4, its public part starting at `start`: the part
/// after, and its server part (`other`).
fn used(start: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", CLOCK)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part("clock--public")), start);
    h.parts.insert((4, part("clock")), idle());
    let mut run = Run::new(&linked, h);
    run.dispatch("Clock", "use", (4, 40), (5, 50)).unwrap();
    (
        run.host().parts[&(4, part("clock--public"))].clone(),
        run.host().parts[&(4, part("clock"))].clone(),
    )
}

#[test]
fn an_enum_with_values_is_kept_in_a_var_as_its_case_and_values() {
    let Some(_) = backend() else { return };
    assert_eq!(errors(CLOCK), []);
    assert_eq!(used(idle()), (running(3, 2.0), running(3, 2.0)));
    assert_eq!(used(running(3, 2.0)), (running(2, 2.0), running(2, 2.0)));
    assert_eq!(used(running(1, 2.0)), (done(3.0), done(3.0)));
    assert_eq!(used(done(3.0)), (idle(), idle()));
}

#[test]
fn the_engine_knows_it_as_an_enum_of_its_cases_values_starting_at_its_case() {
    let Some(backend) = backend() else { return };
    let decls = declared(&backend, &linked(build(&backend, &[("mod.pta", CLOCK)])));
    // Written `Phase.idle`, and left to its first case (which carries nothing).
    assert_eq!(default_of(&decls, "clock--public"), idle());
    assert_eq!(default_of(&decls, "clock"), idle());
    let schema = format!("{:?}", schema_of(&decls, "clock--public"));
    for word in ["Enum", "idle", "running", "left", "at", "done", "after"] {
        assert!(schema.contains(word), "{word}: {schema}");
    }
}

#[test]
fn a_var_of_an_enum_with_values_starts_at_a_case_that_carries_nothing() {
    if backend().is_none() {
        return;
    }
    let decl = |member: &str| {
        format!(
            "enum Phase {{\n    running(left: int)\n    idle\n}}\n\ncomponent Clock {{\n    {member}\n}}\n"
        )
    };
    // Its first case carries values, which nothing gives.
    let got = errors(&decl("var phase: Phase"));
    assert_eq!(
        got,
        [(
            "P0434",
            "`phase` would start at `running`, whose values nothing gives: write the case it starts at".to_string()
        )]
    );
    // A case that carries nothing is written out.
    assert_eq!(errors(&decl("var phase: Phase = .idle")), []);
    // A case with values isn't a starting value written out.
    assert_eq!(
        errors(&decl("var phase = Phase.running(left: 3)"))
            .iter()
            .map(|e| e.0)
            .collect::<Vec<_>>(),
        ["P0409"]
    );
    // A case's value the engine can't keep is still refused.
    let got = errors(
        "enum Hold {\n    nothing\n    one(who: Entity)\n}\n\ncomponent Clock {\n    var held = Hold.nothing\n}\n",
    );
    assert_eq!(got.iter().map(|e| e.0).collect::<Vec<_>>(), ["P0407"]);
}
