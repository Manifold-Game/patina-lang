//! Rung 13, stage 0: what the engine does for a questbook before this compiler
//! builds one (`specs/rung-13.md`, stage 0's confirmations). Prints its findings and
//! asserts what the spec rests on; nothing here is gated.
//!
//! - `a_raise_on_the_realm_carrier`: a component listed for the realm scope sits on
//!   the realm's carrier; a request to the carrier reaches its handler, and an event
//!   the handler raises on the carrier is heard by the carrier's component next tick.
//! - `a_team_component_reaches_its_members`: a `sync(owner)` part on a team's entity
//!   is sent to the team's members and to nobody else.
//! - `a_chapter_in_the_engine_form`: a chapter declared as the compiler will write the
//!   schema loads, and its canonical bytes read as section 1.1 says. Waits on E8 (it
//!   runs the data stage directly until then).

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const MOD: &str = "patina-qprobe";
const PACK: &str = "patina-e2e-qprobe";

const MANIFEST: &str = r#"[package]
id = "patina-qprobe"
name = "patina-qprobe"
display_name = "Patina quest probe"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qprobe.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// Rung 13 stage 0: a realm carrier's component, poked by a request.
component RealmProbe {
    var pokes = 0
    var pings = 0

    event ping

    on ping { pings += 1 }

    on request poke(player: Player) {
        pokes += 1
        emit ping
    }
}

// Put on a team's entity by the test: who receives its owner part.
component TeamProbe {
    sync(owner) var marks = 7
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-qprobe:realm",
    scope: Realm("manifold:default"),
    components: ["patina-qprobe:realm_probe"],
)
"#;

const PARTY: &str = r#"(id: "patina-qprobe:party", allied: true)
"#;

/// The schema as stage 3 will write it for `quests.pta`, `tasks.pta` and
/// `rewards.pta` (keys as strings here: this pack has no items or creatures).
const DATA_KINDS: &str = r#"(
    kinds: [(name: "chapter", dir: "quests", root: "Chapter")],
    types: [
        Struct(name: "Chapter", fields: [
            (name: "title", ty: String),
            (name: "icon", ty: String),
            (name: "order", ty: Int, default: Some("0")),
            (name: "quests", ty: List(Named("Quest"))),
        ]),
        Struct(name: "MapAt", fields: [(name: "x", ty: Int), (name: "y", ty: Int)]),
        Struct(name: "Quest", fields: [
            (name: "id", ty: String),
            (name: "title", ty: String),
            (name: "at", ty: Named("MapAt")),
            (name: "requires", ty: List(String), default: Some("[]")),
            (name: "tasks", ty: List(Named("Task"))),
            (name: "rewards", ty: List(Named("Reward"))),
        ]),
        Struct(name: "Task", fields: [(name: "id", ty: String), (name: "kind", ty: Trait("QuestTask"))]),
        Struct(name: "Reward", fields: [(name: "id", ty: String), (name: "kind", ty: Trait("QuestReward"))]),
        Trait(name: "QuestTask"),
        Trait(name: "QuestReward"),
        Struct(name: "Collect", offers: ["QuestTask"], fields: [
            (name: "item", ty: String),
            (name: "count", ty: Int, default: Some("1")),
        ]),
        Struct(name: "Kill", offers: ["QuestTask"], fields: [
            (name: "creature", ty: String),
            (name: "count", ty: Int, default: Some("1")),
        ]),
        Struct(name: "Items", offers: ["QuestReward"], fields: [
            (name: "item", ty: String),
            (name: "count", ty: Int, default: Some("1")),
        ]),
        Struct(name: "Coins", offers: ["QuestReward"], fields: [(name: "amount", ty: Int)]),
    ],
)
"#;

/// `harvest.quest.ron` with this mod's key and `at` as a `MapAt`.
const HARVEST: &str = r#"Chapter(
    id: "patina-qprobe:harvest",
    title: "The First Harvest",
    icon: "game:wheat",
    quests: [
        (id: "first_seeds", title: "Seeds of Change", at: (x: 0, y: 0),
         tasks: [(id: "seeds", kind: Collect(item: "base:wheat_seeds", count: 16))],
         rewards: [(id: "bread", kind: Items(item: "base:bread", count: 4))]),
        (id: "night_gardener", title: "Night Gardener", at: (x: 2, y: 0),
         requires: ["first_seeds"],
         tasks: [(id: "petals", kind: Collect(item: "game:night_petal", count: 8)),
                 (id: "golem", kind: Kill(creature: "frostcraft:ice_golem"))],
         rewards: [(id: "lantern", kind: Items(item: "game:moon_lantern")),
                   (id: "coins", kind: Coins(amount: 50))]),
    ],
)
"#;

struct Rig {
    server: Server,
    _tmp: tempfile::TempDir,
    _session: Session,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/probe.pta", SCRIPT);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
    write(&dir, "data/team_kinds/party.ron", PARTY);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the probe compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    Rig {
        server,
        _tmp: tmp,
        _session: session,
    }
}

/// A client joined, with its body arrived; its connection id, lasting player id and
/// body.
fn join(
    server: &mut Server,
    name: &str,
    others: &mut [&mut Client],
) -> (Client, u64, [u8; 16], u64) {
    let mut client = server.join(name).expect("joins");
    let player = client.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        let mut all: Vec<&mut Client> = others.iter_mut().map(|c| &mut **c).collect();
        all.push(&mut client);
        server.step_with(&mut all, 1).unwrap();
        body = support::body_of(server, player);
        if body.is_some() {
            break;
        }
    }
    let body = body.expect("a body");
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
    (client, player, uuid, body)
}

/// The realm carrier of `manifold:default`.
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
fn a_raise_on_the_realm_carrier() {
    let mut r = rig();
    let (mut ada, peer, uuid, _) = join(&mut r.server, "ada", &mut []);
    r.server.step_with(&mut [&mut ada], 10).unwrap();
    let carrier = realm_carrier(&mut r.server);
    let key = format!("{MOD}:realm_probe");
    let before = support::part_or_none(&mut r.server, carrier, &key);
    eprintln!(
        "stage 0: the realm carrier #{carrier} holds `{key}`: {:?}",
        before.is_some()
    );
    assert!(
        before.is_some(),
        "the realm scope's component is on the realm carrier"
    );
    let submitted = r
        .server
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
                "patina-qprobe:realm_probe",
                "poke",
                Vec::new(),
                false,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    eprintln!("stage 0: a request to the realm carrier: {submitted:?}");
    let mut seen = Vec::new();
    for tick in 1..=6 {
        r.server.step_with(&mut [&mut ada], 1).unwrap();
        let bytes = support::part(&mut r.server, carrier, &key);
        let mut at = 0;
        let pokes = support::int_at(&bytes, &mut at);
        let pings = support::int_at(&bytes, &mut at);
        seen.push((tick, pokes, pings));
    }
    eprintln!("stage 0: (tick after the request, pokes, pings): {seen:?}");
    eprintln!("stage 0: problems: {:?}", support::notices(&mut r.server));
    let last = seen.last().unwrap();
    assert_eq!(
        (last.1, last.2),
        (1, 1),
        "the request ran once and its raise was heard once"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_team_component_reaches_its_members() {
    let mut r = rig();
    let (mut ada, _, ada_uuid, _) = join(&mut r.server, "ada", &mut []);
    let (mut bo, _, _, _) = join(&mut r.server, "bo", &mut [&mut ada]);
    let part = format!("{MOD}:team_probe--owner");
    let type_id = patina_manifold::decls::type_id(&part);
    let made = r
        .server
        .with_world(move |world| {
            let team = manifold_engine::teams::create(
                world,
                &["patina-qprobe:party"],
                manifold_engine::teams::TeamScope::Experience,
            )
            .map_err(|e| format!("{e:?}"))?;
            manifold_engine::teams::join(world, team, ada_uuid, 0).map_err(|e| format!("{e:?}"))?;
            let bytes = {
                let data = std::sync::Arc::clone(
                    &*world.resource::<std::sync::Arc<manifold_engine::data::DataRegistries>>(),
                );
                let meta = world.resource::<manifold_engine::ComponentMetaRegistry>();
                meta.get_str(&part)
                    .and_then(|m| manifold_engine::archetype::novel_base_bytes(m, Some(&data)))
                    .ok_or("no default for the part")?
            };
            if !world.structural().insert_novel(team, type_id, bytes) {
                return Err("the part was refused on the team".to_string());
            }
            Ok(team.to_bits())
        })
        .unwrap();
    eprintln!("stage 0: a team with ada, the probe's owner part inserted: {made:?}");
    let team = made.expect("the team is made");
    r.server.step_with(&mut [&mut ada, &mut bo], 20).unwrap();
    let to_ada = support::sent(&mut r.server, &ada, &format!("{MOD}:team_probe--owner"));
    let to_bo = support::sent(&mut r.server, &bo, &format!("{MOD}:team_probe--owner"));
    eprintln!(
        "stage 0: team #{team}'s owner part sent to ada (member): {to_ada:?}; to bo: {to_bo:?}"
    );
    assert!(
        to_ada.iter().any(|(_, b)| support::int_at(b, &mut 0) == 7),
        "the member receives the team's owner part"
    );
    assert!(to_bo.is_empty(), "a non-member receives nothing");
    r.server.shutdown().unwrap();
}

/// A reader of canonical bytes.
struct Bytes<'a>(&'a [u8], usize);

impl Bytes<'_> {
    fn varint(&mut self) -> u64 {
        support::varint(self.0, &mut self.1)
    }
    fn int(&mut self) -> i64 {
        support::zigzag(self.varint())
    }
    fn string(&mut self) -> String {
        let n = self.varint() as usize;
        let s = String::from_utf8(self.0[self.1..self.1 + n].to_vec()).unwrap();
        self.1 += n;
        s
    }
}

#[test]
fn a_chapter_in_the_engine_form() {
    // Waits on E8: a mod can't ship `data/declarations/data_kinds.ron` yet, since
    // the loader refuses it. Until E8 merges, the data stage the loader feeds is run
    // here directly, with the probe's files, as the engine's own
    // `guest_kind_tests.rs` runs it: a test aid, not the engine's behaviour. Once
    // it merges, the rig writes the files into the mod and this reads them back
    // from the booted session.
    use manifold_engine::data::{DataSide, DataStage, ModData, register_engine_registries};
    let files: std::collections::BTreeMap<String, Vec<u8>> = [
        ("declarations/data_kinds.ron", DATA_KINDS),
        ("quests/harvest.ron", HARVEST),
    ]
    .into_iter()
    .map(|(p, t)| (p.to_string(), t.as_bytes().to_vec()))
    .collect();
    let mut stage = DataStage::new();
    register_engine_registries(&mut stage);
    stage.add_mod(ModData::new(MOD, files));
    let data = match stage.run(DataSide::Server).into_result() {
        Ok(data) => data,
        Err(errors) => panic!("the chapter loads: {errors}"),
    };
    let entries: Vec<(String, Vec<u8>)> = data
        .guest_kind("patina-qprobe:chapter")
        .expect("the kind is loaded")
        .iter()
        .map(|(_, key, e)| (key.to_string(), e.bytes.clone()))
        .collect();
    assert_eq!(entries.len(), 1);
    let (key, bytes) = &entries[0];
    eprintln!("stage 0: entry {key}, {} bytes: {bytes:02x?}", bytes.len());
    let mut b = Bytes(bytes, 0);
    let mut words = vec![b.string(), b.string(), b.int().to_string()];
    let quests = b.varint();
    for _ in 0..quests {
        let (id, title, x, y) = (b.string(), b.string(), b.int(), b.int());
        let requires: Vec<String> = (0..b.varint()).map(|_| b.string()).collect();
        let mut tasks = Vec::new();
        for _ in 0..b.varint() {
            let (tid, kind) = (b.string(), b.string());
            let (what, count) = (b.string(), b.int());
            tasks.push(format!("{tid}={kind}({what}, {count})"));
        }
        let mut rewards = Vec::new();
        for _ in 0..b.varint() {
            let (rid, kind) = (b.string(), b.string());
            rewards.push(match kind.as_str() {
                "Coins" => format!("{rid}=Coins({})", b.int()),
                _ => format!("{rid}={kind}({}, {})", b.string(), b.int()),
            });
        }
        words.push(format!("{id} \"{title}\" at ({x}, {y}) requires {requires:?} tasks {tasks:?} rewards {rewards:?}"));
    }
    assert_eq!(b.1, bytes.len(), "every byte read");
    for w in &words {
        eprintln!("stage 0: {w}");
    }
    assert_eq!(key, "patina-qprobe:harvest");
    assert_eq!(&words[..3], ["The First Harvest", "game:wheat", "0"]);
    assert!(words[4].contains(
        "tasks [\"petals=Collect(game:night_petal, 8)\", \"golem=Kill(frostcraft:ice_golem, 1)\"]"
    ));
}
