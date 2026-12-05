//! Rung 13, stage 3: a mod folder's data files of a kind its scripts declare, read
//! by the driver: checked in the build, and the kind's schema written beside the
//! component (`data/declarations/data_kinds.ron`). The key namespace is the
//! `mod.toml`'s `namespace` when it names one.

mod review_driver_support;
use review_driver_support::{backend, root, session};

use std::rc::Rc;

use patina::disk::MemDisk;

const TOML: &str = "[package]
id = \"patina-quests-probe\"
name = \"patina-quests-probe\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"patina_quests_probe.component.wasm\"
namespace = \"game\"
data_format = 1
";

const TYPES: &str = "pub data Chapter in \"quests/\"
pub struct Chapter {
    id: string
    title: string
    icon: Item
    quests: [Quest]
}
pub struct MapAt {
    x: int
    y: int
}
pub struct Quest {
    id: string
    title: string
    at: MapAt
    requires: [ref Quest] = []
    tasks: [TaskEntry]
    rewards: [Reward] = []
}
pub struct TaskEntry {
    id: string
    kind: QuestTask
}
pub struct Reward {
    id: string
    kind: QuestReward
}
pub trait QuestTask {
    fn goal() -> int => 1
}
pub trait QuestReward {
    fn worth() -> int => 1
}
pub struct Collect: QuestTask {
    item: Item
    count: int = 1
}
pub struct Kill: QuestTask {
    creature: Archetype
    count: int = 1
}
pub struct Items: QuestReward {
    item: Item
    count: int = 1
}
pub struct CoinReward: QuestReward {
    amount: int
}
component Book {
    var n = 0
}
";

/// The assets the chapter names, as the mod's own data would declare them.
const ASSETS: &str = "item base:wheat_seeds\nitem base:bread\nitem game:night_petal\nitem game:moon_lantern\nitem game:wheat\nprefab frostcraft:ice_golem\n";

fn disk(chapter: &str) -> Rc<MemDisk> {
    let disk = Rc::new(MemDisk::new());
    disk.put("mod/mod.toml", TOML.as_bytes());
    disk.put("mod/scripts/quests.pta", TYPES.as_bytes());
    disk.put("mod/assets.txt", ASSETS.as_bytes());
    disk.put("mod/data/quests/harvest.ron", chapter.as_bytes());
    disk
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

#[test]
fn a_chapter_builds_and_its_kind_is_declared() {
    let Some(backend) = backend() else { return };
    let disk = disk(&read("examples/scripts/11-questbook/harvest.quest.ron"));
    let mut s = session(&disk, &backend, &[]);
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    let schema = disk
        .text("mod/data/declarations/data_kinds.ron")
        .expect("the schema is written");
    assert!(
        schema.contains("(name: \"chapter\", dir: \"quests\", root: \"Chapter\"),"),
        "{schema}"
    );
    assert!(
        schema.contains("Struct(name: \"Collect\", offers: [\"QuestTask\"], fields: ["),
        "{schema}"
    );
}

#[test]
fn u2_stops_the_build_at_its_circle() {
    let Some(backend) = backend() else { return };
    let disk = disk(&read("examples/scripts/11-questbook/mistakes/u2.ron"));
    let mut s = session(&disk, &backend, &[]);
    let out = s.build(true, false).unwrap();
    assert!(!out.built);
    // As the driver says them: the file, line and column, then the words.
    let said = out.diagnostics.join("\n");
    assert!(said.contains("data/quests/harvest.ron:9:"), "{said}");
    assert!(
        said.contains("first_seeds requires night_gardener, which requires first_seeds."),
        "{said}"
    );
    assert_eq!(said.matches("error").count(), 1, "{said}");
}

/// Q37 (the owner's decision, 2026-12-05): base-quests' patch of base-player's body
/// (`data/archetypes/player.update.ron`) gives every player base-items' `CoinPurse`, so
/// the pack's `CoinReward` reaches it on any player (`to.CoinPurse.earn`) and builds; a
/// player without one fails the claim at that line, in the engine's words (the e2e's
/// `base_questbook::runtime::a_coin_reward_for_a_player_without_a_purse_fails_the_claim`). Without
/// the patch's purse the same code is P0212 at the reward's `to`: nothing else says the
/// player carries it. Read from the base checkout.
#[test]
fn base_quests_patch_tells_its_code_every_player_carries_a_purse() {
    let Some(backend) = backend() else { return };
    let with = review_driver_support::base_with(&["base-quests"]);
    let with: Vec<&str> = with
        .iter()
        .map(String::as_str)
        .filter(|w| *w != "base-quests")
        .collect();
    let (disk, mut s) = review_driver_support::open(&backend, "base-quests", &with);
    let rewards = disk.text("mod/scripts/rewards.pta").unwrap();
    assert!(
        rewards.contains("        to.CoinPurse.earn(amount, from: \"quest reward\")\n"),
        "{rewards}"
    );
    let out = s.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    let patch = "mod/data/archetypes/player.update.ron";
    let text = disk.text(patch).unwrap();
    assert!(text.contains("\"base:coin_purse\": (),"), "{text}");
    disk.put(patch, text.replace("\"base:coin_purse\": (),", ""));
    let out = s.build(false, false).unwrap();
    assert!(!out.built);
    // The pack's one warning (P0890, a loop in progress.pta) stays; the one error is
    // the reward's.
    let codes: Vec<_> = out.codes().into_iter().filter(|c| *c != "P0890").collect();
    assert_eq!(codes, ["P0212"], "{:#?}", out.diagnostics);
    assert!(
        out.diagnostics
            .iter()
            .any(|d| d.contains("`to` might not have a CoinPurse") && d.contains("rewards.pta")),
        "{:#?}",
        out.diagnostics
    );
}
