//! R9-4 (the owner's decision, 2026-12-05): an optional whose none is a value its type
//! never takes (`Task?`, a placed thing's `Team?`, a handle's `WorldSpace?`), synced
//! where a screen can read it, travels as the engine's `Option` of its value, so a
//! screen reads none as nothing, not as that value. A var only the server holds keeps
//! the value alone. Built against Manifold's real host bundle and run on a scripted
//! host. Fails without an engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const NEST: &str = "component Nest {
    sync var team: Team? = none
    sync(owner) var space: WorldSpace? = none
    sync var t: Task? = none
    sync var seen = 0
    var held: Task? = none

    on use(other) {
        if let tm = team {
            seen += 1
        }
        if let s = space {
            seen += 10
        }
        if let k = t {
            seen += 100
        }
        held = t
        t = none
    }
}
";

fn kinds(decls: &Value, local: &str) -> Vec<(String, String)> {
    schema_of(decls, local)
        .iter()
        .map(|(n, k)| (n.clone(), patina_manifold::package::kind_text(k)))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(n, k)| (n.to_string(), k.to_string()))
        .collect()
}

/// Each synced optional of a niche is declared the engine's `Option` of its value, and
/// starts as none's tag; the server's own keeps its value alone.
#[test]
fn a_synced_optional_of_a_niche_is_declared_an_option() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("nest.pta", NEST)]));
    let decls = declared(&backend, &linked);
    assert_eq!(
        kinds(&decls, "nest--public"),
        pairs(&[
            ("team", "Option(I64)"),
            ("t", "Option(I64)"),
            ("seen", "I64")
        ])
    );
    assert_eq!(
        kinds(&decls, "nest--owner"),
        pairs(&[("space", "Option(I64)")])
    );
    assert_eq!(kinds(&decls, "nest"), pairs(&[("held", "I64")]));
    assert_eq!(default_of(&decls, "nest--public"), [0, 0, 0]);
    assert_eq!(default_of(&decls, "nest--owner"), [0]);
    assert_eq!(default_of(&decls, "nest"), [0]);
}

/// The bytes are the engine's `Option`: a tag, then the value when there is one. A
/// run reads a team and a task that are there, and none of a space; it writes the
/// task as none (its tag) and keeps it in the server's var as its value alone.
#[test]
fn a_synced_optional_of_a_niche_travels_as_a_tag_and_its_value() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("nest.pta", NEST)]));
    let mut h = Scripted::new();
    let public = Bytes::default()
        .byte(1)
        .int(77)
        .byte(1)
        .int(5)
        .int(0)
        .done();
    h.parts.insert((4, part("nest--public")), public);
    h.parts
        .insert((4, part("nest--owner")), Bytes::default().byte(0).done());
    h.parts
        .insert((4, part("nest")), Bytes::default().int(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Nest", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("nest--public"))],
        Bytes::default().byte(1).int(77).byte(0).int(101).done(),
        "the team kept, the task none, 1 + 100 seen"
    );
    assert_eq!(
        run.host().parts[&(4, part("nest"))],
        Bytes::default().int(5).done(),
        "the server's var: the task's value alone"
    );
}
