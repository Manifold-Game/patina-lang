//! A var of a component on another entity is read through an optional chain as it
//! is on the entity itself [C3, F1] (independent audit, 2026-12-05, finding 8): the
//! catalogue gives P0909 only for client code reading another mod's component.
//! Without an engine each test passes without building.

mod review_sema_support;
use review_sema_support::alone;

#[test]
fn a_var_is_read_through_an_optional_chain() {
    let Some(o) = alone(
        "component Health {
    var current = 10.0
}

component Sentry {
    var seen = 0.0

    on every 1s {
        let foes = entity.nearby(Health, within: 12m)
        seen = foes.first?.Health.current ?? 0.0
        seen = entity.nearby(Health, within: 12m).first?.Health.current ?? 0.0
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert!(
        o.build
            .linked
            .as_ref()
            .unwrap()
            .pir
            .functions
            .iter()
            .any(|f| f.name.starts_with("Health.") && f.name.contains("current")),
        "Health's var is read through its function"
    );
}
