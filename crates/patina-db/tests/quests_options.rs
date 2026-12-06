//! A quest's options and its one-off checks, in a chapter's data [Q1, Q5, Q6]:
//! `visible`, `optional`, `repeat: Every("1d")`, `auto_claim`, the `Choice` and `Loot`
//! kinds of reward, each checked and built; a struct of one field written with its
//! value alone (`Every("1d")`); and a `Check(Script("world.Homes.has_bed"))` task,
//! whose function is checked against the mod's world components both ways.

mod review_sema_support;
use review_sema_support::{Out, Seen, assets, backend};

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;

/// A questbook's data structs, with every option a quest has, the reward kinds
/// `Items`, `Choice` and `Loot`, and the task kinds `Collect` and `Check`.
const TYPES: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    title: text
    quests: [Quest]
}

pub struct MapAt {
    x: int
    y: int
}

pub enum Visible { always, when_open, when_done }

// Dailies, on real time.
pub struct Every {
    period: time
}

pub struct Quest {
    id: string
    title: text
    at: MapAt
    requires: [ref Quest] = []
    visible: Visible = .always
    optional: bool = false
    repeat: Every? = none
    auto_claim: bool = false
    tasks: [TaskEntry] = []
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

// A one-off condition: a world component's function.
pub struct Check: QuestTask {
    condition: Script
}

pub struct Items: QuestReward {
    item: Item
    count: int = 1
}

// One of several rewards, the one the player chose.
pub struct Choice: QuestReward {
    of: [QuestReward]
}

// A roll of a loot table.
pub struct Loot: QuestReward {
    table: LootTable
}

component Homes {
    let bed = @base:bread
    var visits = 0

    fn has_bed(player: Player) -> bool => player.inventory.count(bed) > 0

    fn tidy(player: Player) -> bool {
        visits += 1
        return true
    }
}
";

fn build(data: &str) -> Option<Out> {
    build_types(TYPES, data)
}

fn build_types(types: &str, data: &str) -> Option<Out> {
    build_types_on(backend()?, types, data)
}

/// [`build_types`] against `backend`.
fn build_types_on(backend: Arc<Backend>, types: &str, data: &str) -> Option<Out> {
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/quests.pta", types.to_string());
    db.set_data("quests/harvest.ron", data.to_string());
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

/// A chapter of one quest, `QUEST` replaced.
const ONE: &str = "Chapter(
    id: \"game:harvest\",
    title: \"The First Harvest\",
    quests: [
        (id: \"a\", title: \"A\", at: (x: 0, y: 0)),
        QUEST
    ],
)
";

fn with(quest: &str) -> String {
    ONE.replace("QUEST", quest)
}

fn errors(o: &Out) -> Vec<(u32, String, &'static str, String)> {
    o.errors()
        .into_iter()
        .map(|e: Seen| (e.line, e.token, e.code, e.message))
        .collect()
}

/// The schema the build wrote for the engine.
fn schema(o: &Out) -> String {
    o.build
        .linked
        .as_ref()
        .expect("it links")
        .data_files
        .iter()
        .find(|(p, _)| p == "data/declarations/data_kinds.ron")
        .expect("the schema is written")
        .1
        .clone()
}

#[test]
fn every_option_of_a_quest_checks_and_builds() {
    let Some(o) = build(
        "Chapter(
    id: \"game:harvest\",
    title: \"The First Harvest\",
    quests: [
        (id: \"seeds\", title: \"Seeds\", at: (x: 0, y: 0)),
        (id: \"fished\", title: \"Gone Fishing\", at: (x: 0, y: 1), optional: true,
         visible: when_open),
        (id: \"secret\", title: \"Night Gardener\", at: (x: 2, y: 0), visible: when_done,
         requires: [\"seeds\"]),
        (id: \"water\", title: \"Water the Rows\", at: (x: 3, y: 0), repeat: Every(\"1d\"),
         auto_claim: true,
         rewards: [(id: \"bread\", kind: Items(item: \"base:bread\"))]),
        (id: \"weekly\", title: \"Weekly\", at: (x: 4, y: 0), repeat: Some(Every(period: \"7d\"))),
        (id: \"pick\", title: \"Pick One\", at: (x: 5, y: 0),
         rewards: [
             (id: \"choose\", kind: Choice(of: [Items(item: \"base:diamond\"), Loot(table: \"game:nightbloom_ripe\")])),
             (id: \"roll\", kind: Loot(table: \"game:nightbloom_ripe\")),
         ]),
    ],
)
",
    ) else {
        return;
    };
    o.clean();
    let schema = schema(&o);
    for line in [
        "(name: \"visible\", ty: Named(\"Visible\"), default: Some(\"always\")),",
        "(name: \"optional\", ty: Bool, default: Some(\"false\")),",
        "(name: \"repeat\", ty: Option(Named(\"Every\"))",
        "(name: \"auto_claim\", ty: Bool, default: Some(\"false\")),",
        "Struct(name: \"Every\", fields: [",
        // A time is its text to the engine, as the file writes it [R8-5].
        "(name: \"period\", ty: String),",
        "Struct(name: \"Choice\", offers: [\"QuestReward\"], fields: [",
        "(name: \"of\", ty: List(Trait(\"QuestReward\"))),",
        "Struct(name: \"Loot\", offers: [\"QuestReward\"], fields: [",
    ] {
        assert!(schema.contains(line), "{line}\n---\n{schema}");
    }
}

/// The engine's backend with the feature `data_server_keys` on or off.
fn server_keys(on: bool) -> Option<Arc<Backend>> {
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&review_sema_support::engine()?)
            .expect("the host bundle");
    if on {
        bundle
            .description
            .features
            .insert("data_server_keys".to_string(), true);
    } else {
        bundle.description.features.remove("data_server_keys");
    }
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

/// A reward naming a team kind and loot tables, entries of registries only servers
/// load.
fn team_loot_types() -> String {
    TYPES.replace(
        "pub struct Items: QuestReward {",
        "pub struct TeamLoot: QuestReward {
    team: TeamKind
    tables: [LootTable] = []
}

pub struct Items: QuestReward {",
    )
}

/// A chapter reaches clients (the questbook screen reads it), and only servers load
/// loot tables and team kinds. An engine with `data_server_keys` checks a `Key` field
/// naming one of their entries on the server at load and leaves it unchecked on a
/// client (Patina question 25, the owner's decision of 2026-12-05), so such a field is
/// a registry reference, as an item's is; the build checks the key too (P0615).
#[test]
fn a_server_only_assets_field_is_a_key_the_server_checks_at_load() {
    let types = team_loot_types();
    let Some(o) = build_types_on(
        server_keys(true).expect("an engine"),
        &types,
        &with(
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), rewards: [(id: \"r\", kind: TeamLoot(team: \"game:nope\"))]),",
        ),
    ) else {
        return;
    };
    assert_eq!(
        errors(&o).first().map(|(l, t, c, _)| (*l, t.as_str(), *c)),
        Some((6, "game:nope", "P0615")),
        "{:#?}",
        errors(&o)
    );
    let Some(o) = build_types_on(server_keys(true).expect("an engine"), &types, &with("")) else {
        return;
    };
    o.clean();
    let schema = schema(&o);
    for line in [
        "(name: \"team\", ty: Key(\"manifold:team-kind\")),",
        "(name: \"tables\", ty: List(Key(\"manifold:loot-table\")), default: Some(\"[]\")),",
        "(name: \"table\", ty: Key(\"manifold:loot-table\")),",
        "(name: \"item\", ty: Key(\"manifold:item-kind\")),",
    ] {
        assert!(
            schema.contains(line),
            "{line}
---
{schema}"
        );
    }
}

/// On an engine without `data_server_keys`, which refuses a kind clients load that
/// names such an entry, the field is its key as a string: the build still checks it
/// (P0615), and the server resolves it at the roll.
#[test]
fn without_data_server_keys_a_server_only_assets_field_is_its_key_as_a_string() {
    let types = team_loot_types();
    let Some(o) = build_types_on(
        server_keys(false).expect("an engine"),
        &types,
        &with(
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), rewards: [(id: \"r\", kind: TeamLoot(team: \"game:nope\"))]),",
        ),
    ) else {
        return;
    };
    assert_eq!(
        errors(&o).first().map(|(l, t, c, _)| (*l, t.as_str(), *c)),
        Some((6, "game:nope", "P0615")),
        "{:#?}",
        errors(&o)
    );
    let Some(o) = build_types_on(server_keys(false).expect("an engine"), &types, &with("")) else {
        return;
    };
    o.clean();
    let schema = schema(&o);
    for line in [
        "(name: \"team\", ty: String),",
        "(name: \"tables\", ty: List(String), default: Some(\"[]\")),",
        "(name: \"table\", ty: String),",
        "(name: \"item\", ty: Key(\"manifold:item-kind\")),",
    ] {
        assert!(
            schema.contains(line),
            "{line}
---
{schema}"
        );
    }
    assert!(!schema.contains("manifold:loot-table"), "{schema}");
    assert!(!schema.contains("manifold:team-kind"), "{schema}");
}

#[test]
fn a_quest_options_mistakes_are_said_at_their_place() {
    for (quest, want) in [
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), visible: secret),",
            (6, "secret", "P0611", "`Visible` has no case `secret`"),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), optional: 1),",
            (6, "1", "P0611", "`optional` is `true` or `false`"),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), auto_claim: \"yes\"),",
            (6, "\"yes\"", "P0611", "`auto_claim` is `true` or `false`"),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), rewards: [(id: \"r\", kind: Loot(table: \"game:nope\"))]),",
            (
                6,
                "game:nope",
                "P0615",
                "there is no loot_table `game:nope`",
            ),
        ),
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), rewards: [(id: \"r\", kind: Choice(of: [Collect(item: \"base:bread\")]))]),",
            (
                6,
                "Collect",
                "P0614",
                "`Collect` doesn't offer `QuestReward`",
            ),
        ),
    ] {
        let Some(o) = build(&with(quest)) else { return };
        let e = errors(&o);
        assert_eq!(
            e.first()
                .map(|(l, t, c, m)| (*l, t.as_str(), *c, m.as_str())),
            Some(want),
            "{quest}\n{e:#?}"
        );
    }
}

#[test]
fn a_struct_of_one_field_is_written_with_its_value_alone() {
    // `Every("1d")` is `Every(period: "1d")` [Q6].
    let Some(o) = build(&with(
        "(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Every(\"1d\")),",
    )) else {
        return;
    };
    o.clean();
    for (quest, want) in [
        // Its one value is checked as the field's.
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Every(1)),",
            (
                6,
                "1",
                "P0611",
                "`period` is a time, as a string".to_string(),
            ),
        ),
        // A struct of two fields is written by name.
        (
            "(id: \"b\", title: \"B\", at: MapAt(1), repeat: Every(\"1d\")),",
            (
                6,
                "MapAt(1)",
                "P0611",
                "`MapAt` has 2 fields: write each by name, `MapAt(x: …, y: …)`".to_string(),
            ),
        ),
        // One field takes one value.
        (
            "(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Every(\"1d\", \"2d\")),",
            (
                6,
                "Every(\"1d\", \"2d\")",
                "P0611",
                "`Every` has 1 fields: write each by name, `Every(period: …)`".to_string(),
            ),
        ),
    ] {
        let Some(o) = build(&with(quest)) else { return };
        let e = errors(&o);
        assert_eq!(
            e.first()
                .map(|(l, t, c, m)| (*l, t.as_str(), *c, m.clone())),
            Some((want.0, want.1, want.2, want.3)),
            "{quest}\n{e:#?}"
        );
    }
}

#[test]
fn a_check_names_a_world_components_function() {
    // `Check(Script(…))`: a task of one field written with its value alone, naming a
    // world component's function that computes only [Q1].
    let Some(o) = build(&with(
        "(id: \"home\", title: \"A Place to Sleep\", at: (x: 2, y: 0),
         tasks: [(id: \"bed\", kind: Check(Script(\"world.Homes.has_bed\")))]),",
    )) else {
        return;
    };
    o.clean();
    let schema = schema(&o);
    // An engine with `features.script_calls` has a `Script` type, which it keys by
    // the mod that wrote it [Q1; the owner's decision, 2026-12-05]; to one without,
    // it is a struct of one field.
    let typed = schema.contains("(name: \"condition\", ty: Script),");
    let lines: &[&str] = match typed {
        true => &["Struct(name: \"Check\", offers: [\"QuestTask\"], fields: ["],
        false => &[
            "Struct(name: \"Check\", offers: [\"QuestTask\"], fields: [",
            "(name: \"condition\", ty: Named(\"Script\")),",
            "Struct(name: \"Script\", fields: [\n            (name: \"name\", ty: String),",
        ],
    };
    for line in lines {
        assert!(schema.contains(line), "{line}\n---\n{schema}");
    }
    assert_eq!(
        schema.contains("Struct(name: \"Script\""),
        !typed,
        "a `Script` is a type or a struct, not both\n---\n{schema}"
    );
}

#[test]
fn a_checks_function_is_checked_both_ways() {
    let task = |written: &str| {
        with(&format!(
            "(id: \"home\", title: \"Home\", at: (x: 2, y: 0), tasks: [(id: \"bed\", kind: Check({written}))]),"
        ))
    };
    for (written, want, fix) in [
        (
            "Script(\"world.Homes.has_bead\")",
            (
                "world.Homes.has_bead",
                "P0624",
                "`Homes` has no function `has_bead`",
            ),
            Some("world.Homes.has_bed"),
        ),
        (
            "Script(\"world.Home.has_bed\")",
            (
                "world.Home.has_bed",
                "P0624",
                "this mod has no component `Home`",
            ),
            Some("world.Homes.has_bed"),
        ),
        (
            "Script(\"has_bed\")",
            (
                "has_bed",
                "P0624",
                "`has_bed` isn't a world component's function: data names one `world.<Component>.<function>`",
            ),
            Some("world.Homes.has_bed"),
        ),
        (
            "Script(\"world.Homes.tidy\")",
            (
                "world.Homes.tidy",
                "P0624",
                "`Homes.tidy` changes something, and a function data names may only work things out",
            ),
            None,
        ),
        (
            "\"world.Homes.has_bed\"",
            (
                "\"world.Homes.has_bed\"",
                "P0611",
                "`condition` is a world component's function, written `Script(\"world.<Component>.<function>\")`",
            ),
            None,
        ),
        (
            "Script(3)",
            (
                "3",
                "P0611",
                "`Script(…)` names a function in a string: `Script(\"world.Homes.has_bed\")`",
            ),
            None,
        ),
    ] {
        let Some(o) = build(&task(written)) else {
            return;
        };
        let e = o.errors();
        let first = e
            .first()
            .unwrap_or_else(|| panic!("an error for {written}"));
        assert_eq!(
            (first.token.as_str(), first.code, first.message.as_str()),
            want,
            "{written}"
        );
        assert_eq!(first.line, 6, "{written}");
        if let Some(fix) = fix {
            assert!(first.fix.contains(fix), "{written}: {}", first.fix);
        }
    }
}

#[test]
fn a_mods_own_struct_named_script_is_that_struct() {
    let types = format!("{TYPES}\npub struct Script {{\n    name: string\n    at: int\n}}\n");
    let Some(o) = build_types(
        &types,
        &with(
            "(id: \"home\", title: \"Home\", at: (x: 2, y: 0), tasks: [(id: \"bed\", kind: Check(condition: Script(name: \"anything\", at: 3)))]),",
        ),
    ) else {
        return;
    };
    o.clean();
    // The mod's struct, with both its fields.
    let schema = schema(&o);
    let script = schema
        .split("Struct(name: \"Script\"")
        .nth(1)
        .unwrap_or_default();
    assert!(script.contains("(name: \"at\", ty: Int)"), "{schema}");
}

/// TYPES with `Check` asked whether its condition holds, by its own function and
/// from a component, and a function of `Homes` that isn't a `Script`'s shape.
fn calling(check_fn: &str, reader: &str) -> String {
    TYPES
        .replace(
            "pub struct Check: QuestTask {\n    condition: Script\n}",
            &format!("pub struct Check: QuestTask {{\n    condition: Script\n\n    {check_fn}\n}}"),
        )
        .replace(
            "component Homes {",
            &format!("{reader}\n\ncomponent Homes {{\n    fn beds(player: Player) -> int => player.inventory.count(bed)\n"),
        )
}

const READER: &str = "component Board {
    fn holds(check: Check, player: Player) -> bool => check.condition(player)
}";

#[test]
fn a_script_is_called_with_a_player_for_a_bool() {
    // The owner's decision, 2026-12-04 [Q1]: code calls a `Script` as a host call,
    // `(Player) -> bool`; it is the world component's function data names, called on
    // the world's carrier.
    let Some(o) = build_types(
        &calling(
            "fn met(player: Player) -> bool => condition(player)",
            READER,
        ),
        &with(
            "(id: \"home\", title: \"A Place to Sleep\", at: (x: 2, y: 0),
         tasks: [(id: \"bed\", kind: Check(Script(\"world.Homes.has_bed\")))]),",
        ),
    ) else {
        return;
    };
    o.clean();
    for f in ["Check.met", "Board.holds"] {
        let pir = o.pir(f);
        // The name data gave it, against the one function data names (its text is
        // the module's data), called on the world's carrier.
        for part in [
            "call patina.rt.str_eq(",
            "call patina.host.world.carrier()",
            "call patina.remote.Homes.has_bed(",
        ] {
            assert!(pir.contains(part), "{f}: {part}\n{pir}");
        }
    }
}

/// A name none of the mod's own functions is goes to the engine: the chain the
/// call makes ends in `patina.data.call_script`, given the run's entity and the
/// player, which calls the function a dependent's data named (`<mod>::…`) through
/// `calls.call-script`, and is `false` for any other [Q1; the owner's decision,
/// 2026-12-05].
#[test]
fn a_name_none_of_the_mods_functions_is_goes_to_the_engine() {
    let Some(o) = build_types(
        &calling(
            "fn met(player: Player) -> bool => condition(player)",
            READER,
        ),
        &with(
            "(id: \"home\", title: \"A Place to Sleep\", at: (x: 2, y: 0),
         tasks: [(id: \"bed\", kind: Check(Script(\"world.Homes.has_bed\")))]),",
        ),
    ) else {
        return;
    };
    o.clean();
    for f in ["Check.met", "Board.holds"] {
        let pir = o.pir(f);
        assert!(
            pir.contains("call patina.data.call_script("),
            "{f}: the engine's call\n{pir}"
        );
    }
}

#[test]
fn a_script_called_wrongly_is_an_error_at_the_call() {
    let data = with(
        "(id: \"home\", title: \"Home\", at: (x: 2, y: 0), tasks: [(id: \"bed\", kind: Check(Script(\"world.Homes.has_bed\")))]),",
    );
    for (call, want) in [
        (
            "condition()",
            (
                "condition",
                "P0313",
                "`condition` is a `Script`: it is called with a player, `condition(player)`",
            ),
        ),
        (
            "condition(player, 2)",
            ("2", "P0318", "`condition` takes 1 argument(s)"),
        ),
        (
            "condition(player: player)",
            (
                "player",
                "P0314",
                "a `Script` is given its player without a label",
            ),
        ),
    ] {
        let Some(o) = build_types(
            &calling(&format!("fn met(player: Player) -> bool => {call}"), ""),
            &data,
        ) else {
            return;
        };
        let e = o.errors();
        let first = e.first().unwrap_or_else(|| panic!("an error for {call}"));
        assert_eq!(
            (first.token.as_str(), first.code, first.message.as_str()),
            want,
            "{call}"
        );
    }
    // A number where the player goes.
    let Some(o) = build_types(
        &calling("fn met(n: int) -> bool => condition(n)", ""),
        &data,
    ) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e.first().map(|e| e.code), Some("P0301"), "{e:#?}");
}

#[test]
fn a_scripts_function_is_given_a_player_and_gives_a_bool() {
    let Some(o) = build_types(
        &calling("fn met(player: Player) -> bool => condition(player)", ""),
        &with(
            "(id: \"home\", title: \"Home\", at: (x: 2, y: 0), tasks: [(id: \"bed\", kind: Check(Script(\"world.Homes.beds\")))]),",
        ),
    ) else {
        return;
    };
    assert_eq!(
        errors(&o),
        [(
            6,
            "world.Homes.beds".to_string(),
            "P0624",
            "code calls a `Script` with a player for a `bool`, and `Homes.beds` isn't `fn beds(player: Player) -> bool`".to_string()
        )]
    );
}

/// The mod of `e2e/manifold/tests/script_calls.rs` builds: a kind of data whose
/// `check` is a `Script`, called from a body's component with each of its players.
#[test]
fn the_e2e_rules_mod_builds() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../e2e/manifold/tests/script_calls.rs"),
    )
    .expect("the e2e test");
    // Its `SRC`, as the test writes it.
    let src = text
        .split("const SRC: &str = \"")
        .nth(1)
        .and_then(|s| s.split("\";\n").next())
        .expect("its SRC")
        .replace("\\\"", "\"");
    let Some(backend) = backend() else { return };
    let mut db = Db::new(backend);
    let mut a = assets();
    a.add("item", "patina-e2e-script:pebble");
    a.add("action", "patina-e2e-script:go");
    db.set_assets(a);
    db.set_file("scripts/rules.pta", src);
    db.set_data(
        "rules/pebble.ron",
        "Rule(id: \"patina-e2e-script:pebble\", check: Script(\"world.Homes.has_pebble\"))\n"
            .to_string(),
    );
    let build = db.build("patina-e2e-script", &Default::default());
    let o = Out { db, build };
    o.clean();
    // The press's handler calls the function the rule names.
    let linked = o.build.linked.as_ref().expect("it links");
    let badge: Vec<String> = linked
        .pir
        .functions
        .iter()
        .filter(|f| f.name.starts_with("Badge."))
        .map(patina_ir::print::function)
        .collect();
    assert!(
        badge
            .iter()
            .any(|f| f.contains("call patina.remote.Homes.has_pebble(")),
        "{badge:#?}"
    );
}

/// A data file holds a time as code writes one, in a string, and a period that is no
/// time is an error at the build, at its text: never a quest that the reading code
/// finds can't repeat [R8-5; the owner's decision, 2026-12-05].
#[test]
fn a_period_that_is_no_time_is_an_error_at_the_build() {
    for good in ["1d", "12h", "90min", "1.5s", "500ms", "3_600s", "0.5d"] {
        let quest =
            format!("(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Every(\"{good}\")),");
        let Some(o) = build(&with(&quest)) else {
            return;
        };
        assert!(errors(&o).is_empty(), "{good}: {:#?}", errors(&o));
    }
    for bad in [
        "1dd", "1x", "d", "1", "1t", "1.2.3h", "-1d", "1 d", "", ".5s", "1e3s",
    ] {
        let quest =
            format!("(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Every(\"{bad}\")),");
        let Some(o) = build(&with(&quest)) else {
            return;
        };
        let e = errors(&o);
        assert_eq!(
            e.first()
                .map(|(l, t, c, m)| (*l, t.as_str(), *c, m.clone())),
            Some((
                6,
                bad,
                "P0611",
                format!("`period` is a time, and `{bad}` is no time")
            )),
            "{bad}
{e:#?}"
        );
    }
    // Written by name too, and its help says how a time is written.
    let Some(o) = build(&with(
        "(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Some(Every(period: \"1dd\"))),",
    )) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!((e[0].code, e[0].token.as_str()), ("P0611", "1dd"));
    assert!(e[0].help.contains("as \"1d\""), "{}", e[0].help);
}

/// A time a struct holds by default is written to the engine's schema as a file would
/// write it, its seconds in a string [R8-5].
#[test]
fn a_times_default_is_written_as_a_file_writes_one() {
    let types = TYPES.replace(
        "    period: time
",
        "    period: time = 1d
",
    );
    let Some(o) = build_types(
        &types,
        &with("(id: \"b\", title: \"B\", at: (x: 1, y: 0), repeat: Every),"),
    ) else {
        return;
    };
    o.clean();
    let schema = schema(&o);
    assert!(
        schema.contains("(name: \"period\", ty: String, default: Some(\"\\\"86400s\\\"\")),"),
        "{schema}"
    );
}
