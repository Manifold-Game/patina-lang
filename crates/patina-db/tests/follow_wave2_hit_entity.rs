//! The entity a predicted trace hit (second engine wave, stage 2): it is set on the
//! player's machine now, but its handle is each machine's own and its lasting id is
//! 0 there. So outside `server { }` predicted code may test whether the aim hit an
//! entity, and may not put that entity into a value or pass it on (`P0847`): what
//! it reached would differ between the two machines (a motion's state, say), and
//! the prediction would be undone on every press with nothing to say why.
//!
//! A component var cannot hold an entity in this compiler (`P0407`), so keeping
//! the hit in synced state cannot be written yet; when it can, it is one more
//! place the same rule looks. Fails without an engine.

mod review_backend_support;

use review_backend_support::*;

/// A marker whose predicted handler is `body`.
fn marker(body: &str) -> String {
    format!(
        "struct Mark {{
    who: Entity
    weight: int = 1
}}

component Marker {{
    sync var casts = 0
    var seen = 0

    fn note(who: Entity) -> int {{ return 1 }}

    predicted on press(@game:cast) {{
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
{body}
    }}
}}
"
    )
}

/// The errors of a marker with `body`: each code, and the text its range covers.
fn errors(
    backend: &std::sync::Arc<patina_manifold::Backend>,
    body: &str,
) -> Vec<(&'static str, String)> {
    let src = marker(body);
    let b = build(backend, &[("marker.pta", &src)]);
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                src[d.range.start as usize..d.range.end as usize].to_string(),
            )
        })
        .collect()
}

#[test]
fn the_hit_entity_is_not_passed_on_outside_a_block() {
    let Some(backend) = backend() else { return };
    // To a function of the mod.
    assert_eq!(
        errors(
            &backend,
            "        if let other = hit.entity { casts += note(other) }"
        ),
        [("P0847", "other".to_string())]
    );
    // Through a local of a local.
    assert_eq!(
        errors(
            &backend,
            "        if let other = hit.entity {\n            let again = other\n            casts += note(again)\n        }"
        ),
        [("P0847", "again".to_string())]
    );
    // Straight from the hit.
    assert_eq!(
        errors(
            &backend,
            "        casts += note(hit.entity ?? entity)"
        ),
        [("P0847", "hit.entity ?? entity".to_string())]
    );
    let src = marker("        if let other = hit.entity { casts += note(other) }");
    let b = build(&backend, &[("marker.pta", &src)]);
    let d = b.diagnostics.iter().find(|d| d.code == "P0847").unwrap();
    assert_eq!(
        d.message,
        "the entity the aim hit is a different number on each machine, so predicted code can only test for it here"
    );
}

#[test]
fn the_hit_entity_is_not_put_into_a_value_outside_a_block() {
    let Some(backend) = backend() else { return };
    assert_eq!(
        errors(
            &backend,
            "        if let other = hit.entity {\n            let mark = Mark(who: other)\n            casts += mark.weight\n        }"
        ),
        [("P0847", "other".to_string())]
    );
}

/// Testing that the aim hit an entity is the same on both machines, and inside
/// `server { }` the entity is the server's own: both build.
#[test]
fn the_hit_entity_may_be_tested_and_is_the_servers_inside_a_block() {
    let Some(backend) = backend() else { return };
    for body in [
        "        if let other = hit.entity { casts += 1 }",
        "        casts += 1\n        server {\n            if let other = hit.entity {\n                let mark = Mark(who: other)\n                seen += note(other) + mark.weight\n            }\n        }",
        "        casts += 1\n        server { seen += note(hit.entity ?? entity) }",
    ] {
        assert_eq!(errors(&backend, body), [], "{body}");
    }
}
