//! The base library's packs on this engine [K10a]: every `base-*` pack of the linked
//! manifold-base checkout ([`support::base_checkout`]) boots, as the game loads them, and
//! carries what the examples name of it. These keys were the test mods' stand-ins
//! (`tests/mods/base-standins`, the magpie's and the tower defense's own data) until the
//! base library had them.

mod support;

use manifold_mod_test::ModTest;
use support::{base_checkout, base_packs, home};

/// Every `base-*` pack folder of the checkout, by name.
fn every_base_pack() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(base_checkout())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("base-"))
        .filter(|n| base_checkout().join(n).join("mod.toml").is_file())
        .collect();
    names.sort();
    names
}

#[test]
fn every_base_pack_boots_and_carries_what_the_examples_name() {
    home();
    let names = every_base_pack();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut test = ModTest::engine_alone();
    for dir in base_packs(&refs) {
        test = test.with_dev_mod(dir);
    }
    let booted = test.boot().expect("the base packs boot on this engine");
    let mut ids = booted.mod_ids();
    ids.sort();
    assert_eq!(ids, names, "every base pack loads");
    let registered = booted.registered().expect("the base packs' input resolves");
    let want = [
        // base-player: `world.tell(…, as: .title)` and its kin [M7], and the frost
        // staff's effects (example 12).
        ("manifold:message-style", "base:title"),
        ("manifold:message-style", "base:subtitle"),
        ("manifold:message-style", "base:hint"),
        ("manifold:effect", "base:effect/slowness"),
        ("manifold:effect", "base:effect/swiftness"),
        // base-items: the magpie's treasures (example 07).
        ("manifold:item-kind", "base:gold_nugget"),
        ("manifold:item-kind", "base:copper_coin"),
        ("manifold:item-kind", "base:diamond"),
        ("manifold:item-kind", "base:glass_bead"),
        // base-logic: the tower defense's road (example 04) [B04].
        ("manifold:archetype", "base:logic/path"),
        // base-items' currency, in Patina: its amount's kind, generated in the
        // base namespace (K1).
        ("manifold:amount-kind", "base:coins"),
        // base-creatures: the magpie's follow and flee (example 07; flee on the
        // engine's E4), its LOD and awareness.
        ("manifold-ai:state-tree", "base:follow"),
        ("manifold-ai:state-tree", "base:flee"),
        ("manifold-ai:lod-profile", "base:ambient_creature"),
        ("manifold-ai:awareness-profile", "base:creature"),
    ];
    let missing: Vec<_> = want
        .iter()
        .filter(|(kind, key)| !registered.keys(kind).contains(key))
        .collect();
    assert!(missing.is_empty(), "the base packs lack {missing:?}");
    // The packs with code (base-items' currency, in Patina) load on both sides and
    // run a tick.
    let ran = booted
        .run_code()
        .expect("the base packs' code loads and runs");
    assert!(
        ran.server_mods.iter().any(|m| m == "base-items"),
        "{:?}",
        ran.server_mods
    );
}
