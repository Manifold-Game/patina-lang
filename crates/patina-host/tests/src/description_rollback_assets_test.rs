use super::*;

/// Second engine wave: the description says which asset kinds the player's
/// machine knows. A kind it does not name is the authority's alone, and so is
/// every kind of a description with no table (an engine before it).
#[test]
fn the_description_says_which_asset_kinds_both_machines_know() {
    let with = HostDescription::parse(
        r#"{"types": {}, "assets": {"sound": "a:sound", "loot_table": "a:loot", "tag": "a:tag"},
                "assets_rollback": {"sound": true, "loot_table": false}}"#,
    )
    .unwrap();
    assert!(with.rollback_asset("sound"));
    assert!(!with.rollback_asset("loot_table"));
    assert!(!with.rollback_asset("tag"), "not named: the server's");
    assert!(with.rollback_assets.is_some());

    let without =
        HostDescription::parse(r#"{"types": {}, "assets": {"sound": "a:sound"}}"#).unwrap();
    assert!(without.rollback_assets.is_none());
    assert!(!without.rollback_asset("sound"));
}
