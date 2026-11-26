use super::*;

/// Second engine wave: the description says which asset kinds the player's
/// machine knows. A kind it does not name is the server's alone, and so is
/// every kind of a description with no table (an engine before it).
#[test]
fn the_description_says_which_asset_kinds_both_machines_know() {
    let with = HostDescription::parse(
        r#"{"kinds": {}, "assets": {"sound": "a:sound", "loot_table": "a:loot", "tag": "a:tag"},
                "assets_predicted": {"sound": true, "loot_table": false}}"#,
    )
    .unwrap();
    assert!(with.asset_predicted("sound"));
    assert!(!with.asset_predicted("loot_table"));
    assert!(!with.asset_predicted("tag"), "not named: the server's");
    assert!(with.assets_predicted.is_some());

    let without =
        HostDescription::parse(r#"{"kinds": {}, "assets": {"sound": "a:sound"}}"#).unwrap();
    assert!(without.assets_predicted.is_none());
    assert!(!without.asset_predicted("sound"));
}
