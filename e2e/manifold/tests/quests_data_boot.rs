//! Rung 13, stage 5: a mod's kinds of data through the real engine. The compiler
//! writes `data/declarations/data_kinds.ron` from `pub data Chapter`, the loader
//! takes it (E8), and a run reads the chapter with `data.all` and `data.revision`
//! through host.json's `Data` members (E1): every quest found, its id full, a `ref`
//! completed, a call through the trait on each task's kind.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const MOD: &str = "patina-qdata";
const PACK: &str = "patina-e2e-qdata";

const MANIFEST: &str = r#"[package]
id = "patina-qdata"
name = "patina-qdata"
display_name = "Patina quest data"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qdata.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"pub data Chapter in "quests/"

pub struct Chapter {
    id: string
    title: string
    quests: [Quest]
}

pub struct Quest {
    id: string
    requires: [ref Quest] = []
    tasks: [TaskEntry]
}

pub struct TaskEntry {
    id: string
    kind: QuestTask
}

pub trait QuestTask {
    fn goal() -> int => 1
}

pub struct Collect: QuestTask {
    item: Item
    count: int = 1
    fn goal() -> int => count
}

pub struct Visit: QuestTask {
    place: string
}

// On the realm's carrier: what a run reads of the mod's chapters.
component Reader {
    var quests = 0
    var goals = 0
    var full = 0
    var refs = 0
    var revision = 0

    on request read(player: Player) {
        for c in data.all(Chapter) {
            for q in c.quests {
                quests += 1
                if q.id == "patina-qdata:harvest/first" { full += 1 }
                for r in q.requires {
                    if r == "patina-qdata:harvest/first" { refs += 1 }
                }
                for t in q.tasks { goals += t.kind.goal() }
            }
        }
        revision = data.revision(Chapter)
    }
}
"#;

const SEED: &str =
    "[ ItemKind(id: \"patina-qdata:seed\", components: { \"manifold:max_stack\": 64 }) ]\n";

const HARVEST: &str = r#"Chapter(
    id: "patina-qdata:harvest",
    title: "The First Harvest",
    quests: [
        (id: "first", tasks: [(id: "seeds", kind: Collect(item: "patina-qdata:seed", count: 16))]),
        (id: "second", requires: ["first"],
         tasks: [(id: "more", kind: Collect(item: "patina-qdata:seed", count: 3)),
                 (id: "go", kind: Visit(place: "mill"))]),
    ],
)
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-qdata:realm",
    scope: Realm("manifold:default"),
    components: ["patina-qdata:reader"],
)
"#;

fn join(server: &mut Server, name: &str) -> (Client, u64, [u8; 16]) {
    let mut client = server.join(name).expect("joins");
    let player = client.player_id().expect("accepted");
    for _ in 0..400 {
        server.step_with(&mut [&mut client], 1).unwrap();
        if support::body_of(server, player).is_some() {
            break;
        }
    }
    let uuid = server
        .with_world(move |world| {
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_id == player)
                .map(|e| e.persistent_uuid.0)
        })
        .unwrap()
        .expect("connected");
    (client, player, uuid)
}

fn realm_carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<&manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>>()
                .iter()
                .find(|(_, c)| {
                    c.get().0
                        == manifold_engine::scope_carrier::Scope::Realm("manifold:default".into())
                })
                .map(|(e, _)| Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default realm has a carrier")
}

#[test]
fn a_run_reads_the_mods_chapters_through_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/quests.pta", SCRIPT);
    write(&dir, "data/items/seed.ron", SEED);
    write(&dir, "data/quests/harvest.ron", HARVEST);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let schema = std::fs::read_to_string(dir.join("data/declarations/data_kinds.ron"))
        .expect("the compiler wrote the schema");
    eprintln!("data: the schema the compiler wrote:\n{schema}");
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let (mut ada, peer, uuid) = join(&mut server, "ada");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let carrier = realm_carrier(&mut server);
    let submitted = server
        .with_world(move |world| {
            let subject = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(carrier).unwrap(),
            );
            manifold_server_state::script_host::requests::submit(
                world,
                peer,
                uuid,
                subject,
                "patina-qdata:reader",
                "read",
                Vec::new(),
                false,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    eprintln!("data: the request: {submitted:?}");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let engine_revision = server
        .with_world(|world| {
            world
                .resource::<std::sync::Arc<manifold_engine::data::DataRegistries>>()
                .guest_kind_revision("patina-qdata:chapter")
        })
        .unwrap();
    let bytes = support::part(&mut server, carrier, &format!("{MOD}:reader"));
    let mut at = 0;
    let read: Vec<i64> = (0..5).map(|_| support::int_at(&bytes, &mut at)).collect();
    eprintln!(
        "data: quests {}, goals {}, full ids {}, refs completed {}, revision {} (the engine's {engine_revision})",
        read[0], read[1], read[2], read[3], read[4]
    );
    eprintln!("data: problems: {:?}", support::notices(&mut server));
    server.shutdown().unwrap();
    // Two quests; goals 16 + 3 + the visit's default 1; `first`'s id full; the
    // ref to it completed; the kind's revision as the engine counts it.
    assert_eq!(&read[..4], [2, 20, 1, 1]);
    assert_eq!(read[4], engine_revision as i64);
}
