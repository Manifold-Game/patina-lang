//! K5 (base-lib-4): a code pack's `pub data` kind, written by the mods that depend on
//! it [Q2]. The pack (`base-quests`, keyed in `base`) declares `pub data Chapter in
//! "quests/"`, its structs and the `QuestTask` trait its chapters' tasks are; a game
//! that depends on it writes `data/quests/orchard.ron`:
//!
//! - the pack's surface carries the kind, and what its `pub` structs offer of its own
//!   `pub` traits;
//! - the game's chapter is checked against the pack's structs, the entry's id in the
//!   game's own namespace, and a task's `kind` takes the pack's structs offering
//!   `QuestTask` and the game's own (`pub struct Harvest: QuestTask`);
//! - the game's `data_kinds.ron` holds its offering structs, offering
//!   `base::QuestTask`, as the engine reads them (base-lib-4 E5);
//! - the game offers each of `QuestTask`'s functions for each such struct under the
//!   struct's offer id (`struct_offer_id("game::Harvest")`), a free call whose bytes
//!   are the struct as data encodes it, then the function's arguments: what the
//!   engine's `calls.call-struct` reaches.
//!
//! And Q2's "and its dependencies" (trait-remainders): the game's own kind with a
//! field of the pack's trait takes the pack's structs too, its schema naming the
//! trait `base::QuestTask`; the pack offers its `pub` structs' functions for its own
//! `pub` trait under their offer ids, so the game's code calls them through the host
//! (`calls.call-struct`), as the pack's code calls the game's (E19).
//! Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use patina_manifold::decls::type_id;
use patina_sema::Interface;
use review_backend_support::*;

/// The pack's scripts: the questbook's data structs, cut down, and a struct that
/// isn't `pub`.
const PACK: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    title: string
    icon: Item
    tasks: [TaskEntry]
}

pub struct TaskEntry {
    id: string
    kind: QuestTask
    after: [ref TaskEntry] = []
}

pub enum Happened { picked_up(kind: Item, amount: int), killed(victim: Archetype) }

pub trait QuestTask {
    fn goal() -> int => 1
    fn counts(what: Happened) -> int
}

pub struct Collect: QuestTask {
    item: Item
    count: int = 1

    fn goal() -> int => count
    fn counts(what: Happened) -> int => match what {
        .picked_up(kind, amount) where kind == item => amount
        else => 0
    }
}

struct Secret: QuestTask {
    n: int

    fn counts(what: Happened) -> int => n
}

component Book {
    var n = 0
}
";

/// The game's own kinds of task: one writes `goal`, one leaves it to the trait; and a
/// struct that offers nothing.
const GAME: &str = "pub struct Harvest: QuestTask {
    crop: Item
    count: int = 1

    fn goal() -> int => count
    fn counts(what: Happened) -> int => match what {
        .picked_up(kind, amount) where kind == crop => amount * 2
        else => 0
    }
}

struct Fence: QuestTask {
    height: int = 1

    fn counts(what: Happened) -> int => height
}

struct Plank {
    n: int
}

component Farm {
    var n = 0
}
";

const ORCHARD: &str = "Chapter(
    id: \"game:orchard\",
    title: \"The Orchard\",
    icon: \"game:wheat\",
    tasks: [
        (id: \"seeds\", kind: Collect(item: \"base:wheat_seeds\", count: 16)),
        (id: \"pick\", kind: Harvest(crop: \"game:wheat\", count: 5), after: [\"seeds\"]),
        (id: \"fence\", kind: Fence()),
    ],
)
";

/// The pack, built as `base-quests` keyed in `base`, and its surface.
fn pack(backend: &Arc<Backend>) -> Interface {
    pack_of(backend, PACK)
}

/// [`pack`], its scripts `scripts`.
fn pack_of(backend: &Arc<Backend>, scripts: &str) -> Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_namespace(Some("base".to_string()));
    db.set_file("scripts/quests.pta", scripts.to_string());
    let b = db.build("base-quests", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the pack builds: {errors:#?}");
    db.interface("base-quests")
}

/// The game of `scripts`, with `data` (path under `data/`, text), against the pack.
fn game(backend: &Arc<Backend>, scripts: &str, data: &[(&str, &str)]) -> Build {
    game_on(backend, pack(backend), scripts, data)
}

/// [`game`], against the pack whose surface is `surface`.
fn game_on(
    backend: &Arc<Backend>,
    surface: Interface,
    scripts: &str,
    data: &[(&str, &str)],
) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_verify(true);
    db.set_assets(assets());
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/farm.pta", scripts.to_string());
    for (path, text) in data {
        db.set_data(path, text.to_string());
    }
    db.build(MOD, &Default::default())
}

/// Each error as (its file, code, message).
fn errors(b: &Build) -> Vec<(String, &'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.file.clone(), d.code, d.message.clone()))
        .collect()
}

#[test]
fn the_packs_surface_carries_its_kind_and_what_its_structs_offer() {
    let Some(backend) = backend() else { return };
    let surface = pack(&backend);
    for line in [
        "pub data Chapter in \"quests/\"",
        "pub struct Collect: QuestTask {",
        "pub struct TaskEntry {",
        "pub trait QuestTask {",
    ] {
        assert!(surface.text.contains(line), "{line}\n---\n{}", surface.text);
    }
    assert!(!surface.text.contains("Secret"), "{}", surface.text);
    assert_eq!(surface.namespace.as_deref(), Some("base"));
}

#[test]
fn a_dependents_chapter_checks_against_the_packs_structs() {
    let Some(backend) = backend() else { return };
    let b = game(&backend, GAME, &[("quests/orchard.ron", ORCHARD)]);
    assert_eq!(errors(&b), []);
    assert!(b.linked.is_some());
}

#[test]
fn a_dependents_chapter_is_checked_like_the_packs_own() {
    let Some(backend) = backend() else { return };
    let wrong = ORCHARD
        .replace("\"game:wheat\",\n", "\"game:wheet\",\n")
        .replace("Fence()", "Plank(n: 1)")
        .replace("count: 5)", "cuont: 5)");
    let wrong = wrong.replace(
        "    ],\n)",
        "        (id: \"secret\", kind: Secret(n: 1)),\n    ],\n)",
    );
    let b = game(&backend, GAME, &[("quests/orchard.ron", &wrong)]);
    let file = "data/quests/orchard.ron".to_string();
    let mut got = errors(&b);
    got.sort();
    let mut want = vec![
        (
            file.clone(),
            "P0615",
            "there is no item `game:wheet`".to_string(),
        ),
        (
            file.clone(),
            "P0612",
            "`Harvest` has no field `cuont`".to_string(),
        ),
        (
            file.clone(),
            "P0614",
            "`Plank` doesn't offer `QuestTask`".to_string(),
        ),
        (
            file.clone(),
            "P0614",
            "there is no struct `Secret`".to_string(),
        ),
    ];
    want.sort();
    assert_eq!(got, want, "{got:#?}");
    // The entry is keyed in the game's namespace, not the pack's: the engine keys a
    // dependent's entry in its own.
    let id = ORCHARD
        .replace("\"game:orchard\"", "\"base:orchard\"")
        .replace(", after: [\"seeds\"]", "");
    let b = game(&backend, GAME, &[("quests/orchard.ron", &id)]);
    assert_eq!(
        errors(&b),
        [(
            file.clone(),
            "P0616",
            "an entry's id is `game:<name>`, in this mod's own namespace".to_string()
        )]
    );
    // A `ref` to nothing.
    let refs = ORCHARD.replace("after: [\"seeds\"]", "after: [\"sedes\"]");
    let b = game(&backend, GAME, &[("quests/orchard.ron", &refs)]);
    assert_eq!(
        errors(&b),
        [(
            file,
            "P0618",
            "there is no task entry `sedes` in this chapter".to_string()
        )]
    );
}

/// The game's own kind, with a field of the pack's trait.
const DIARY: &str = "
pub data Diary in \"diary/\"

pub struct Diary {
    id: string
    task: QuestTask
}

component Reader {
    sync var goals = 0

    on use(user: Entity) {
        for d in data.all(Diary) {
            goals += d.task.goal()
        }
    }
}
";

/// The game's own kind with a field of the pack's trait takes the pack's structs
/// offering it as well as the game's own (Q2's "and its dependencies"): its schema
/// names the trait by the pack's namespace, `Trait("base::QuestTask")`, which the
/// engine finds the pack's structs by, and declares no trait of its own.
#[test]
fn the_games_own_kind_takes_the_packs_structs_too() {
    let Some(backend) = backend() else { return };
    let b = game(
        &backend,
        &format!("{GAME}{DIARY}"),
        &[
            (
                "diary/one.ron",
                "Diary(id: \"game:one\", task: Collect(item: \"base:wheat_seeds\"))",
            ),
            (
                "diary/two.ron",
                "Diary(id: \"game:two\", task: Harvest(crop: \"game:wheat\"))",
            ),
        ],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let linked = linked(b);
    let (_, schema) = linked
        .data_files
        .iter()
        .find(|(p, _)| p == "data/declarations/data_kinds.ron")
        .expect("the schema is written");
    for line in [
        "(name: \"task\", ty: Trait(\"base::QuestTask\")",
        "Struct(name: \"Harvest\", offers: [\"base::QuestTask\"], fields: [",
    ] {
        assert!(schema.contains(line), "{line}\n---\n{schema}");
    }
    for not in ["Collect", "Trait(name:"] {
        assert!(!schema.contains(not), "{not}\n---\n{schema}");
    }
    // A call through the pack's struct goes to the host, on an engine that delimits
    // another mod's struct (E19).
    if backend.bundle.description.features.get("data_delimited") == Some(&true) {
        let names: Vec<&str> = linked
            .pir
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert!(
            names
                .iter()
                .any(|n| n.starts_with(patina_ir::DATA_CALL_STRUCT)),
            "{names:?}"
        );
        assert!(names.contains(&"patina.host.xcall_struct"), "{names:?}");
    }
}

/// A struct the engine can't find for the field: a misspelt one is still an error at
/// its name, with the structs the field takes.
#[test]
fn a_struct_neither_mod_offers_is_still_an_error() {
    let Some(backend) = backend() else { return };
    let b = game(
        &backend,
        &format!("{GAME}{DIARY}"),
        &[(
            "diary/one.ron",
            "Diary(id: \"game:one\", task: Plank(n: 1))",
        )],
    );
    assert_eq!(
        errors(&b),
        [(
            "data/diary/one.ron".to_string(),
            "P0614",
            "`Plank` doesn't offer `QuestTask`".to_string()
        )]
    );
}

/// The pack offers each of its `pub` structs' functions for its own `pub` trait its
/// kind takes, under the struct's offer id (`base::Collect#struct`): a dependent's
/// own kind holds them, and the dependent calls them through the host (Q2). A
/// struct that isn't `pub` (`Secret`) offers nothing.
#[test]
fn the_pack_offers_its_pub_structs_for_its_own_trait() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_namespace(Some("base".to_string()));
    db.set_file("scripts/quests.pta", PACK.to_string());
    let linked = linked(db.build("base-quests", &Default::default()));
    let collect = type_id("base::Collect#struct");
    let method = |f: &str| type_id(&format!("base::QuestTask::{f}"));
    let mut got: Vec<(u64, u64)> = offers(&backend, &linked)
        .into_iter()
        .map(|(c, m, _)| (c, m))
        .collect();
    got.sort();
    let mut want = vec![(collect, method("goal")), (collect, method("counts"))];
    want.sort();
    assert_eq!(got, want);
}

/// The pack's kind owns its folder: the game's own kind can't have it too.
#[test]
fn a_dependencys_kind_keeps_its_folder() {
    let Some(backend) = backend() else { return };
    let scripts = format!(
        "{GAME}
pub data Note in \"quests/\"

pub struct Note {{
    id: string
}}
"
    );
    let b = game(&backend, &scripts, &[]);
    assert_eq!(
        errors(&b),
        [(
            "scripts/farm.pta".to_string(),
            "P0404",
            "`quests/` is already a kind of data: `base-quests`'s `Chapter`".to_string()
        )]
    );
}

/// The game's schema holds its structs that offer the pack's trait, offering it as
/// the engine reads the pack's kind: `base::QuestTask`. It declares no kind of its
/// own.
#[test]
fn the_games_schema_offers_the_packs_trait() {
    let Some(backend) = backend() else { return };
    let linked = linked(game(&backend, GAME, &[("quests/orchard.ron", ORCHARD)]));
    let (_, schema) = linked
        .data_files
        .iter()
        .find(|(p, _)| p == "data/declarations/data_kinds.ron")
        .expect("the schema is written");
    for line in [
        "    kinds: [\n    ],",
        "Struct(name: \"Harvest\", offers: [\"base::QuestTask\"], fields: [",
        "(name: \"crop\", ty: Key(\"manifold:item-kind\")),",
        "(name: \"count\", ty: Int, default: Some(\"1\")),",
        "Struct(name: \"Fence\", offers: [\"base::QuestTask\"], fields: [",
    ] {
        assert!(schema.contains(line), "{line}\n---\n{schema}");
    }
    for not in ["Plank", "Collect", "Chapter", "Trait(name:"] {
        assert!(!schema.contains(not), "{not}\n---\n{schema}");
    }
    // A game that offers nothing for the pack's data writes no schema.
    let plain = linked_plain(&backend);
    assert!(
        plain
            .data_files
            .iter()
            .all(|(p, _)| p != "data/declarations/data_kinds.ron")
    );
}

fn linked_plain(backend: &Arc<Backend>) -> patina_manifold::Linked {
    linked(game(
        backend,
        "struct Plank {\n    n: int\n}\n\ncomponent Farm {\n    var n = 0\n}\n",
        &[],
    ))
}

/// Each offer as (component, method, the function's name).
fn offers(backend: &Backend, linked: &patina_manifold::Linked) -> Vec<(u64, u64, String)> {
    let decls = declared(backend, linked);
    let calls = at(&decls, "calls");
    // A mod the engine calls nothing of declares no calls.
    if matches!(calls, patina_host::Value::Option(None)) {
        return Vec::new();
    }
    let names: Vec<(u64, String)> = items(at(calls, "functions"))
        .iter()
        .map(|f| (uint(at(f, "id")), text(at(f, "name")).to_string()))
        .collect();
    items(at(calls, "offers"))
        .iter()
        .map(|o| {
            let function = uint(at(o, "function"));
            let name = names
                .iter()
                .find(|(id, _)| *id == function)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| panic!("offer of an undeclared function {function:#x}"));
            (uint(at(o, "component")), uint(at(o, "method")), name)
        })
        .collect()
}

/// Each of the trait's functions, for each of the game's structs that offer it,
/// under the struct's offer id: the default `Fence` leaves to the trait too. And
/// each struct declares that it offers the trait, in the shape the game was built
/// against.
#[test]
fn the_game_offers_its_structs_functions_by_their_offer_ids() {
    let Some(backend) = backend() else { return };
    let linked = linked(game(&backend, GAME, &[("quests/orchard.ron", ORCHARD)]));
    let harvest = type_id("game::Harvest#struct");
    let fence = type_id("game::Fence#struct");
    let method = |f: &str| type_id(&format!("base::QuestTask::{f}"));
    let mut got = offers(&backend, &linked);
    got.sort();
    let mut want = vec![
        (harvest, method("goal"), "game::Harvest.goal".to_string()),
        (
            harvest,
            method("counts"),
            "game::Harvest.counts".to_string(),
        ),
        (fence, method("goal"), "game::Fence.goal".to_string()),
        (fence, method("counts"), "game::Fence.counts".to_string()),
    ];
    want.sort();
    assert_eq!(got, want);
    let decls = declared(&backend, &linked);
    let offered: Vec<u64> = items(at(&decls, "traits"))
        .iter()
        .filter(|t| text(at(t, "key")) == "base::QuestTask")
        .filter_map(|t| match at(t, "role") {
            patina_host::Value::Variant(name, Some(payload)) if name == "Offers" => {
                Some(uint(at(payload, "component")))
            }
            _ => None,
        })
        .collect();
    assert_eq!(offered, [harvest, fence]);
    // The plain game offers nothing.
    assert!(offers(&backend, &linked_plain(&backend)).is_empty());
}

const INPUT: u32 = 5 << 20;

/// The host's call of the struct's offered function, as `calls.call-struct` makes it:
/// no entity, and the struct's data bytes before the arguments.
fn call_struct(run: &mut Run<'_>, entry: &str, args: &[u8]) -> Vec<u8> {
    run.m.mem.ensure(INPUT + args.len() as u32 + 8);
    run.m.mem.write(INPUT, args).unwrap();
    let out = run
        .call(
            &format!("patina.offer.{entry}"),
            &[
                Val::I32(1),
                Val::I64(0),
                Val::I32(INPUT as i32),
                Val::I32(args.len() as i32),
            ],
        )
        .unwrap_or_else(|e| panic!("{entry}: {e:?}"));
    let bytes = run
        .m
        .mem
        .read(out[0].i32() as u32, out[1].i32() as u32)
        .unwrap()
        .to_vec();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    bytes
}

/// The game's struct answers from the bytes the library hands over: its own fields
/// (`Harvest(crop: "game:wheat", count: 5)`, as data encodes it), then the
/// function's arguments; a default the struct left out answers for it.
#[test]
fn the_games_struct_answers_from_its_bytes() {
    let Some(backend) = backend() else { return };
    let linked = linked(game(&backend, GAME, &[("quests/orchard.ron", ORCHARD)]));
    let mut host = Scripted::new();
    host.server = true;
    let mut run = Run::new(&linked, host);
    let harvest = Bytes::default().text("game:wheat").int(5).done();
    assert_eq!(
        call_struct(&mut run, "Harvest.goal", &harvest),
        Bytes::default().int(5).done()
    );
    // `.picked_up(kind: "game:wheat", amount: 3)`: its crop, twice the amount.
    let picked = |kind: &str| {
        let mut args = harvest.clone();
        args.extend(Bytes::default().uint(0).text(kind).int(3).done());
        args
    };
    assert_eq!(
        call_struct(&mut run, "Harvest.counts", &picked("game:wheat")),
        Bytes::default().int(6).done()
    );
    assert_eq!(
        call_struct(&mut run, "Harvest.counts", &picked("game:night_petal")),
        Bytes::default().int(0).done()
    );
    // `Fence(height: 2)`: `goal` is the trait's, `counts` its own.
    let fence = Bytes::default().int(2).done();
    assert_eq!(
        call_struct(&mut run, "Fence.goal", &fence),
        Bytes::default().int(1).done()
    );
    let mut args = fence.clone();
    args.extend(Bytes::default().uint(1).text("game:golem").done());
    assert_eq!(
        call_struct(&mut run, "Fence.counts", &args),
        Bytes::default().int(2).done()
    );
}

/// The pack's code calls a trait function on the structs its chapters hold, and a
/// dependent's struct among them goes through the host (`calls.call-struct`): every
/// system declares that trait function (`CallRef::Method`), so the engine stages what
/// each offer of it reads and writes. Undeclared, a dependent's acting function (a
/// game's `QuestReward.give`) ran with none of its writes staged, and changed
/// nothing (questbook-rest, batch V).
#[test]
fn the_packs_calls_on_its_datas_structs_declare_the_trait_function() {
    let Some(backend) = backend() else { return };
    let tally = format!(
        "{PACK}
component Tally {{
    var n = 0

    on use(user: Player) {{
        for chapter in data.all(Chapter) {{
            for task in chapter.tasks {{ n += task.kind.counts(.picked_up(@base:wheat_seeds, amount: 1)) }}
        }}
    }}
}}
"
    );
    let mut db = Db::new(Arc::clone(&backend));
    db.set_verify(true);
    db.set_assets(assets());
    db.set_namespace(Some("base".to_string()));
    db.set_file("scripts/quests.pta", tally);
    let linked = linked(db.build("base-quests", &Default::default()));
    let decls = declared(&backend, &linked);
    let counts = type_id("base::QuestTask::counts");
    let systems = items(at(at(&decls, "calls"), "systems"));
    assert!(!systems.is_empty(), "the pack has a system: {decls:#?}");
    for system in systems {
        let declared: Vec<u64> = items(at(system, "calls"))
            .iter()
            .filter_map(|c| match c {
                patina_host::Value::Variant(name, Some(id)) if name == "Method" => Some(uint(id)),
                _ => None,
            })
            .collect();
        assert!(
            declared.contains(&counts),
            "`{}` declares `QuestTask.counts`: {declared:x?}",
            text(at(system, "system"))
        );
    }
}

/// A pack's struct that holds a `Script`, named by a dependent's chapter: the pack's
/// schema says the field is a `Script`, so the engine keys the value by the game
/// that wrote it (`game::world.Farm.ripe`); the game's data is checked against its
/// own functions, and the game offers the function under the script's key
/// (`script_offer_id`) for the shape the pack's code calls it with, as a function
/// that reads and writes nothing: what the pack's `calls.call-script` reaches [Q1;
/// the owner's decision, 2026-12-05].
#[test]
fn a_dependents_script_in_a_dependencys_struct_is_offered_for_the_engines_call() {
    let Some(backend) = backend() else { return };
    let pack_text = format!(
        "{PACK}
pub struct Check: QuestTask {{
    condition: Script

    fn counts(what: Happened) -> int => 0
}}
"
    );
    let surface = {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_namespace(Some("base".to_string()));
        db.set_file("scripts/quests.pta", pack_text);
        let b = db.build("base-quests", &Default::default());
        assert_eq!(errors(&b), [], "the pack builds");
        let linked = linked(b);
        let (_, schema) = linked
            .data_files
            .iter()
            .find(|(p, _)| p == "data/declarations/data_kinds.ron")
            .expect("the pack writes its schema");
        assert!(
            schema.contains("(name: \"condition\", ty: Script)"),
            "{schema}"
        );
        db.interface("base-quests")
    };
    assert!(
        surface.text.contains("condition: Script"),
        "{}",
        surface.text
    );
    let game = |chapter: &str| {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_interfaces(vec![surface.clone()]);
        db.set_file(
            "scripts/farm.pta",
            "component Farm {
    fn ripe(player: Player) -> bool => true
}
"
            .to_string(),
        );
        db.set_data("quests/orchard.ron", chapter.to_string());
        db.build(MOD, &Default::default())
    };
    let chapter = |name: &str| {
        format!(
            "Chapter(
    id: \"game:orchard\",
    title: \"The Orchard\",
    icon: \"game:wheat\",
    tasks: [(id: \"ripe\", kind: Check(Script(\"{name}\")))],
)
"
        )
    };
    let b = game(&chapter("world.Farm.ripe"));
    assert_eq!(errors(&b), [], "the game's chapter builds");
    let linked = linked(b);
    let offer = type_id(&format!("{MOD}::world.Farm.ripe#script"));
    let shape = type_id("patina::Script(here: Entity, player: Player) -> bool");
    let name = format!("{MOD}::script.world.Farm.ripe");
    assert!(
        offers(&backend, &linked).contains(&(offer, shape, name.clone())),
        "{:x?}",
        offers(&backend, &linked)
    );
    // It computes only: it declares no write, so the engine runs it.
    let decls = declared(&backend, &linked);
    let f = items(at(at(&decls, "calls"), "functions"))
        .iter()
        .find(|f| text(at(f, "name")) == name)
        .expect("the script's function is declared");
    assert_eq!(uint(at(f, "signature")), shape);
    for writes in ["writes", "write_components"] {
        let w = f
            .field(writes)
            .or_else(|| f.field("access").and_then(|a| a.field(writes)));
        if let Some(w) = w {
            assert!(
                matches!(w, patina_host::Value::List(l) if l.is_empty()),
                "{writes}: {f:#?}"
            );
        }
    }
    // It looks at the world and changes nothing: it runs with the entity domain
    // to read only, where a function another mod calls has it to write.
    let script = items(at(at(&decls, "script"), "function_domains"))
        .iter()
        .find(|d| uint(at(d, "function")) == uint(at(f, "id")))
        .map(|d| items(at(d, "domains")).to_vec())
        .expect("the script's domains are declared");
    assert_eq!(script.len(), 1, "{script:?}");
    assert!(
        matches!(at(&script[0], "domain"), patina_host::Value::Variant(n, None) if n == "Entity"),
        "{script:?}"
    );
    assert!(matches!(
        at(&script[0], "read"),
        patina_host::Value::Bool(true)
    ));
    assert!(
        matches!(at(&script[0], "write"), patina_host::Value::Bool(false)),
        "a script writes nothing: {script:?}"
    );
    // The name is still checked against the game's own functions.
    let b = game(&chapter("world.Farm.rip"));
    assert_eq!(
        errors(&b),
        [(
            "data/quests/orchard.ron".to_string(),
            "P0624",
            "`Farm` has no function `rip`".to_string()
        )]
    );
}

/// The mods of `e2e/manifold/tests/script_dependents.rs` build: the library's kind
/// of data whose `check` is a `Script`, called from its `Badge`; and the game, whose
/// rule names its own world component's function, offered for the library's call
/// [Q1; the owner's decision, 2026-12-05].
#[test]
fn the_e2e_script_dependents_mods_build() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../e2e/manifold/tests/script_dependents.rs"),
    )
    .expect("the e2e test");
    // Its sources, as the test writes them.
    let src = |name: &str| {
        text.split(&format!("const {name}: &str = \""))
            .nth(1)
            .and_then(|s| s.split("\";\n").next())
            .expect("its source")
            .replace("\\\"", "\"")
    };
    let Some(backend) = backend() else { return };
    let lib = "patina-e2e-scriptlib";
    let game = "patina-e2e-scriptgame";
    let surface = {
        let mut db = Db::new(Arc::clone(&backend));
        let mut a = assets();
        a.add("action", format!("{lib}:go"));
        db.set_assets(a);
        db.set_file("scripts/rules.pta", src("LIB_SRC"));
        let b = db.build(lib, &Default::default());
        assert_eq!(errors(&b), [], "the library builds");
        let linked = linked(b);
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
                .any(|f| f.contains("call patina.data.call_script(")),
            "{badge:#?}"
        );
        db.interface(lib)
    };
    let mut db = Db::new(Arc::clone(&backend));
    let mut a = assets();
    a.add("item", format!("{game}:pebble"));
    db.set_assets(a);
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/homes.pta", src("GAME_SRC"));
    db.set_data(
        "rules/pebble.ron",
        format!("Rule(id: \"{game}:pebble\", check: Script(\"world.Homes.has_pebble\"))\n"),
    );
    let b = db.build(game, &Default::default());
    assert_eq!(errors(&b), [], "the game builds");
    let linked = linked(b);
    let offer = type_id(&format!("{game}::world.Homes.has_pebble#script"));
    assert!(
        offers(&backend, &linked)
            .iter()
            .any(|(c, _, n)| *c == offer && *n == format!("{game}::script.world.Homes.has_pebble")),
        "{:x?}",
        offers(&backend, &linked)
    );
}

/// Q11 [the owner's decision, 2026-12-05]: a call of a `Script` a data entry names
/// counts as server-only in predicted code: outside `server { }` it is refused at the
/// call, as a host call only the server answers is, and inside it builds.
#[test]
fn a_script_call_is_the_servers_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let lib = |body: &str| {
        format!(
            "pub data Rule in \"rules/\"

pub struct Rule {{
    id: string
    check: Script
}}

component Badge {{
    var met = 0
    sync var presses = 0

    predicted on press(@game:go) {{
        presses += 1
        {body}
    }}
}}
"
        )
    };
    let build = |src: String| {
        let mut db = Db::new(Arc::clone(&backend));
        let mut a = assets();
        a.add("action", "game:go".to_string());
        db.set_assets(a);
        db.set_file("scripts/rules.pta", src);
        db.build(MOD, &Default::default())
    };
    let outside = build(lib("for p in entity.players {
            for r in data.all(Rule) {
                if r.check(p) { presses += 1 }
            }
        }"));
    let errs = errors(&outside);
    assert!(
        errs.iter()
            .any(|(_, _, m)| m.contains("a `Script` another mod's data names")),
        "{errs:#?}"
    );
    let inside = build(lib("server {
            for p in entity.players {
                for r in data.all(Rule) {
                    if r.check(p) { met += 1 }
                }
            }
        }"));
    assert_eq!(
        errors(&inside),
        [],
        "inside `server {{ }}` it is the server's"
    );
}

/// Q39: a field the pack marks `any` (`any after_one: [ref TaskEntry]`) is on its
/// surface as written, so a dependent's chapter is checked by it as the pack's own: a
/// circle with a way out through it builds, and one without is refused at its circle.
#[test]
fn a_dependencys_any_field_is_a_way_out_of_a_circle_in_the_dependents_data() {
    let Some(backend) = backend() else { return };
    let marked = PACK.replace(
        "    after: [ref TaskEntry] = []
",
        "    after: [ref TaskEntry] = []
    any after_one: [ref TaskEntry] = []
",
    );
    let surface = pack_of(&backend, &marked);
    assert!(
        surface.text.contains("any after_one: [ref TaskEntry] = []"),
        "{}",
        surface.text
    );
    let chapter = |fence: &str| {
        ORCHARD.replace(
            "(id: \"fence\", kind: Fence()),",
            &format!(
                "(id: \"fence\", kind: Fence(), after_one: [\"gate\"{fence}]),
        (id: \"gate\", kind: Fence(), after: [\"fence\"]),"
            ),
        )
    };
    let out = chapter(", \"seeds\"");
    let b = game_on(
        &backend,
        surface.clone(),
        GAME,
        &[("quests/orchard.ron", &out)],
    );
    assert_eq!(errors(&b), []);
    let shut = chapter("");
    let b = game_on(&backend, surface, GAME, &[("quests/orchard.ron", &shut)]);
    assert_eq!(
        errors(&b),
        [(
            "data/quests/orchard.ron".to_string(),
            "P0619",
            "fence after_one gate, which after fence.".to_string()
        )]
    );
}
