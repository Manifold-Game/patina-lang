//! A `client component`'s var, which doesn't save, may keep a map by item ids [O6]
//! (independent audit, 2026-12-05, finding 10); a server component's still may not
//! (P0407). Without an engine each test passes without building.

mod review_sema_support;
use review_sema_support::alone;

#[test]
fn a_client_components_var_keeps_a_map_by_item_ids() {
    let Some(o) = alone(
        "client component Watch {
    var seen: [ItemId: int] = [:]
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn a_server_components_var_still_cant() {
    let Some(o) = alone(
        "component Watch {
    var seen: [ItemId: int] = [:]
}
",
    ) else {
        return;
    };
    assert_eq!(o.only().code, "P0407");
}
