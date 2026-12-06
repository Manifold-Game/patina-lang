//! A component var holding an enum whose cases carry values [A9; the owner's
//! decision, 2026-12-05]: saved and synced as its case, then that case's values, as
//! one that may be missing is without its tag. It starts at a case written out, with
//! its values when it carries some (`var phase: Phase = .running(3)`) [Q45; the
//! owner's decision, 2026-12-05], or at its first case when no starting value is
//! written and that case carries nothing. The engine knows it as an enum with each
//! case's fields, so a screen shows it by its case's name with its values (the
//! engine's binding, proved in `e2e/manifold/tests/r7_answers.rs` and
//! `e2e/manifold/tests/r8_lang.rs`). Run against a scripted host; fails without an
//! engine.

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
fn a_var_of_an_enum_with_values_starts_at_a_case_written_out_or_its_first_bare_case() {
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
    // A case that carries nothing is written out, and so is one with its values
    // [Q45].
    assert_eq!(errors(&decl("var phase: Phase = .idle")), []);
    assert_eq!(errors(&decl("var phase = Phase.running(left: 3)")), []);
    assert_eq!(errors(&decl("var phase: Phase = .running(3)")), []);
    // A case's value the engine can't keep is still refused.
    let got = errors(
        "enum Hold {\n    nothing\n    one(who: Entity)\n}\n\ncomponent Clock {\n    var held = Hold.nothing\n}\n",
    );
    assert_eq!(got.iter().map(|e| e.0).collect::<Vec<_>>(), ["P0407"]);
}

// ---- Q45: a var starts at a case with its values [the owner's decision, 2026-12-05] ----

const STARTED: &str = "enum Phase {
    idle
    running(left: int, at: Vec3)
    done(after: time)
}

component Clock {
    sync var phase: Phase = .running(3, at: Vec3(x: 0m, y: 2m, z: 0m))
    var other = Phase.done(after: 3s)
    sync(owner) var later: Phase = .running(left: 9, at: Vec3(x: 1m, y: 0m, z: -1m))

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

fn running_at(left: i64, at: [f64; 3]) -> Vec<u8> {
    let mut b = Bytes::default().uint(1).int(left);
    for x in at {
        b = b.float(x);
    }
    b.done()
}

#[test]
fn a_var_starts_at_a_case_with_its_values_saved_and_synced_as_case_and_values() {
    let Some(backend) = backend() else { return };
    assert_eq!(errors(STARTED), []);
    let decls = declared(&backend, &linked(build(&backend, &[("mod.pta", STARTED)])));
    // Synced to every player: the case, then its values, as the engine keeps it.
    assert_eq!(
        default_of(&decls, "clock--public"),
        running_at(3, [0.0, 2.0, 0.0])
    );
    // Saved on the server: the case and its one value.
    assert_eq!(default_of(&decls, "clock"), done(3.0));
    // Synced to the owner alone, its values labelled.
    assert_eq!(
        default_of(&decls, "clock--owner"),
        running_at(9, [1.0, 0.0, -1.0])
    );
    // The engine knows each as an enum of its cases' values.
    for part in ["clock--public", "clock", "clock--owner"] {
        let schema = format!("{:?}", schema_of(&decls, part));
        for word in ["Enum", "idle", "running", "left", "at", "done", "after"] {
            assert!(schema.contains(word), "{part} {word}: {schema}");
        }
    }
}

#[test]
fn a_var_that_starts_at_a_case_with_values_runs_from_there() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("mod.pta", STARTED)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    // The entity as the engine makes it: each part at its declared default.
    for part_name in ["clock--public", "clock", "clock--owner"] {
        h.parts
            .insert((4, part(part_name)), default_of(&decls, part_name));
    }
    let mut run = Run::new(&linked, h);
    run.dispatch("Clock", "use", (4, 40), (5, 50)).unwrap();
    // From `.running(3, …)` one step down, its place kept.
    assert_eq!(
        run.host().parts[&(4, part("clock--public"))],
        running_at(2, [0.0, 2.0, 0.0])
    );
    assert_eq!(
        run.host().parts[&(4, part("clock"))],
        running_at(2, [0.0, 2.0, 0.0])
    );
}

#[test]
fn a_case_written_out_gives_each_value_it_carries_as_a_value_written_out() {
    if backend().is_none() {
        return;
    }
    let decl = |member: &str| {
        format!(
            "enum Phase {{\n    idle\n    running(left: int, at: Vec3)\n}}\n\ncomponent Clock {{\n    {member}\n}}\n"
        )
    };
    let codes = |member: &str| {
        errors(&decl(member))
            .into_iter()
            .map(|e| e.0)
            .collect::<Vec<_>>()
    };
    // A value it carries left out, which has no default.
    assert_eq!(
        errors(&decl("var phase: Phase = .running(3)")),
        [("P0433", "this `.running` needs its `at`".to_string())]
    );
    // A value it doesn't carry.
    assert_eq!(
        codes("var phase: Phase = .running(3, at: Vec3(x: 0m, y: 0m, z: 0m), speed: 2)"),
        ["P0316"]
    );
    // A value after the first without its label.
    assert_eq!(
        codes("var phase: Phase = .running(3, Vec3(x: 0m, y: 0m, z: 0m))"),
        ["P0315"]
    );
    // A value of another type.
    assert_eq!(
        codes("var phase: Phase = .running(true, at: Vec3(x: 0m, y: 0m, z: 0m))"),
        ["P0301"]
    );
    // A value worked out, not written out.
    assert_eq!(
        codes("var phase: Phase = .running(1 + 2, at: Vec3(x: 0m, y: 0m, z: 0m))"),
        ["P0409"]
    );
    // A place with an axis left out.
    assert_eq!(
        codes("var phase: Phase = .running(3, at: Vec3(x: 0m, y: 0m))"),
        ["P0433"]
    );
    // A case the enum hasn't.
    assert_eq!(codes("var phase: Phase = .walking(3)"), ["P0207"]);
}

/// A case's values' defaults fill in what a case written out leaves out [H4].
#[test]
fn a_value_a_case_written_out_leaves_out_takes_its_default() {
    let Some(backend) = backend() else { return };
    let src = "enum Phase {
    idle
    running(left: int = 5, fast: bool = true)
}

component Clock {
    sync var phase: Phase = .running(fast: false)
}
";
    assert_eq!(errors(src), []);
    let decls = declared(&backend, &linked(build(&backend, &[("mod.pta", src)])));
    assert_eq!(
        default_of(&decls, "clock--public"),
        Bytes::default().uint(1).int(5).uint(0).done()
    );
}
