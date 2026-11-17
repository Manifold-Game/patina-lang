//! Rung 13, stage 8: the questbook of `examples/scripts/11-questbook` end to end,
//! through the real engine (`specs/rung-13.md`, stage 8). The mod is the example's
//! scripts and chapter with the stand-ins of `tests/mods/patina-quests`; the
//! currency is `tests/mods/patina-quests-gold`, which grants the questbook minting.
//! A `base` pack gives the seeds and the bread, a `frostcraft` pack the golem, and
//! the players' pack a body carrying the questbook's progress, its stream and the
//! purse, with a pouch and a collector.

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use manifold_ecs::Entity;
use manifold_mod_test::{Client, Identity, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const PACK: &str = "patina-e2e-quests";
const QUESTS: &str = "game";

const BASE_MANIFEST: &str = r#"[package]
id = "base-e2e-items"
name = "base-e2e-items"
display_name = "Base items (tests)"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "data-pack"
data_format = 1
namespace = "base"
"#;

const BASE_ITEMS: &str = r#"[
    ItemKind(id: "base:wheat_seeds", components: { "manifold:max_stack": 64 }),
    ItemKind(id: "base:bread", components: { "manifold:max_stack": 16 }),
]
"#;

const FROST_MANIFEST: &str = r#"[package]
id = "frostcraft-e2e"
name = "frostcraft-e2e"
display_name = "Frostcraft creatures (tests)"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "data-pack"
data_format = 1
namespace = "frostcraft"
"#;

const FROST_STATS: &str = r#"[
    Stat(id: "frostcraft:max_health", base: 20.0, min: 1.0, max: 1000.0),
    Stat(id: "frostcraft:health", kind: Resource(max: "frostcraft:max_health",
         on_max_change: KeepFraction), base: 20.0, min: 0.0, max: 1000.0),
]
"#;

const GOLEM: &str = r#"Archetype(id: "frostcraft:ice_golem", persistence: Session, components: {
    "manifold-sim:position": (), "manifold-sim:yaw": (),
    "manifold-gameplay:stats": (base: { "frostcraft:max_health": 20.0 }),
    "manifold-gameplay:damage-receiver": (resource: "frostcraft:health",
        death: (corpse: Linger(ticks: 5), despawn: AfterCorpse)),
})
"#;

/// Four slots, which the questbook's calls reach (`container.access`).
const POUCH: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-quests:pouch",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([
            (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
            (principal: Node("container.access"), allow: [View, Deposit, Withdraw]),
        ]),
        sections: [
            Section(name: "pouch", topology: List(4)),
        ],
        aliases: {},
    ),
]
"#;

const DROP: &str = r#"Archetype(id: "patina-e2e-quests:item_drop", persistence: Saved,
    spatial_layers: ["patina-e2e-quests:item"], bounds_radius: 0.25,
    components: { "manifold-sim:position": () })
"#;
const DROP_LAYER: &str = "SpatialLayer(id: \"patina-e2e-quests:item\")\n";
const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-quests:item_drop")),
]) ]
"#;

/// Another mod that reports to the questbook: a visit, two at a time.
const REPORTER_MANIFEST: &str = r#"[package]
id = "patina-qreport"
name = "patina-qreport"
display_name = "Patina quest reporter"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qreport.component.wasm"
data_format = 1

[deps]
game = "*"

[runtime]
memory = "scratch"
"#;

const REPORTER: &str = r#"// On the realm's carrier: tells the questbook a player visited.
component Reporter {
    on request visit(player: Player) {
        player.realm.Happenings.report(player, key: "visits", amount: 2)
    }
}
"#;

const REPORTER_REALM: &str = r#"ScopeComponents(
    id: "patina-qreport:realm",
    scope: Realm("manifold:default"),
    components: ["patina-qreport:reporter"],
)
"#;

/// How the rig is put together.
#[derive(Clone, Copy, Default)]
struct Setup {
    /// The currency grants the questbook nothing: every `Coins` reward fails.
    no_grant: bool,
    /// The harvest's first goal, in place of the example's 16.
    first_goal: Option<u32>,
}

struct Rig {
    server: Server,
    tmp: tempfile::TempDir,
}

/// The mods and packs, built in the rig's folder.
#[derive(Clone)]
struct Dirs {
    quests: PathBuf,
    gold: PathBuf,
    base: PathBuf,
    frost: PathBuf,
    pack: PathBuf,
    reporter: PathBuf,
}

/// The questbook's mod: the stand-ins' folder, the example's scripts, and its
/// chapter under `data/quests/` (its first goal changed when `first_goal` says).
fn write_quests(dir: &Path, setup: Setup) {
    support::copy_sources("patina-quests", dir);
    let example = support::repo().join("examples/scripts/11-questbook");
    for e in std::fs::read_dir(&example).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "pta") {
            std::fs::copy(&p, dir.join("scripts").join(e.file_name())).unwrap();
        }
    }
    let mut chapter = std::fs::read_to_string(example.join("harvest.quest.ron")).unwrap();
    if let Some(goal) = setup.first_goal {
        chapter = chapter.replace(
            "Collect(item: \"base:wheat_seeds\", count: 16)",
            &format!("Collect(item: \"base:wheat_seeds\", count: {goal})"),
        );
    }
    write(dir, "data/quests/harvest.ron", &chapter);
}

fn write_all(root: &Path, setup: Setup) -> Dirs {
    let dirs = Dirs {
        quests: root.join("game"),
        gold: root.join("patina-quests-gold"),
        base: root.join("base-e2e-items"),
        frost: root.join("frostcraft-e2e"),
        pack: root.join(PACK),
        reporter: root.join("patina-qreport"),
    };
    support::copy_sources("patina-quests-gold", &dirs.gold);
    if setup.no_grant {
        write(
            &dirs.gold,
            "data/declarations/mint_grants.ron",
            "[\n    (kind: \"patina-quests-gold:gold\", minters: []),\n]\n",
        );
    }
    write(&dirs.base, "mod.toml", BASE_MANIFEST);
    write(&dirs.base, "data/items/base.ron", BASE_ITEMS);
    write(&dirs.frost, "mod.toml", FROST_MANIFEST);
    write(&dirs.frost, "data/stats/health.ron", FROST_STATS);
    write(&dirs.frost, "data/archetypes/ice_golem.ron", GOLEM);
    player_pack(
        &dirs.pack,
        PACK,
        &[
            "game:happenings",
            "game:quest_progress",
            "game:quest_progress--owner",
            "patina-quests-gold:coin_purse",
            "patina-quests-gold:coin_purse--owner",
            "\"manifold-item:container\": (layout: \"patina-e2e-quests:pouch\")",
            "\"manifold-item:collector\": (radius: Const(300))",
        ],
        true,
    );
    write(&dirs.pack, "data/container_layouts/pouch.ron", POUCH);
    write(&dirs.pack, "data/archetypes/item_drop.ron", DROP);
    write(&dirs.pack, "data/spatial-layers/item.ron", DROP_LAYER);
    write(&dirs.pack, "data/gameplay/config.update.ron", DROP_CONFIG);
    write_quests(&dirs.quests, setup);
    write(&dirs.reporter, "mod.toml", REPORTER_MANIFEST);
    write(&dirs.reporter, "scripts/reporter.pta", REPORTER);
    write(
        &dirs.reporter,
        "data/scope_components/realm.ron",
        REPORTER_REALM,
    );
    dirs
}

fn build_all(dirs: &Dirs) {
    Session::open(&dirs.gold, &[])
        .build()
        .unwrap_or_else(|e| panic!("the currency compiles: {e:#?}"));
    let with = [
        dirs.gold.clone(),
        dirs.base.clone(),
        dirs.frost.clone(),
        dirs.pack.clone(),
    ];
    Session::open(&dirs.quests, &with)
        .build()
        .unwrap_or_else(|e| panic!("the questbook compiles: {e:#?}"));
    Session::open(&dirs.reporter, std::slice::from_ref(&dirs.quests))
        .build()
        .unwrap_or_else(|e| panic!("the reporter compiles: {e:#?}"));
}

fn serve(dirs: &Dirs, saves: &Path) -> Server {
    let booted = ModTest::at(&dirs.quests)
        .with_dev_mod(&dirs.gold)
        .with_dev_mod(&dirs.reporter)
        .with_dev_mod(&dirs.base)
        .with_dev_mod(&dirs.frost)
        .with_dev_mod(&dirs.pack)
        .boot()
        .expect("the mods boot");
    booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(saves)
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

fn rig(setup: Setup) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = write_all(tmp.path(), setup);
    build_all(&dirs);
    let server = serve(&dirs, &tmp.path().join("saves"));
    Rig { server, tmp }
}

/// A player in the rig: their client, connection, lasting id and body.
struct P {
    client: Client,
    peer: u64,
    uuid: [u8; 16],
    body: u64,
}

fn arrive(server: &mut Server, mut client: Client) -> P {
    let peer = client.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        server.step_with(&mut [&mut client], 1).unwrap();
        body = support::body_of(server, peer);
        if body.is_some() {
            break;
        }
    }
    let uuid = server
        .with_world(move |world| {
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_id == peer)
                .map(|e| e.persistent_uuid.0)
        })
        .unwrap()
        .expect("connected");
    P {
        client,
        peer,
        uuid,
        body: body.expect("a body"),
    }
}

fn join(server: &mut Server, name: &str) -> P {
    let client = server.join(name).expect("joins");
    arrive(server, client)
}

fn step(server: &mut Server, ps: &mut [&mut P], ticks: u32) {
    let mut clients: Vec<&mut Client> = ps.iter_mut().map(|p| &mut p.client).collect();
    server.step_with(&mut clients, ticks).unwrap();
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

/// A request from `p` to the realm carrier's `component` (its key), with `args`.
fn request(server: &mut Server, p: &P, component: &'static str, name: &'static str, args: Vec<u8>) {
    let carrier = realm_carrier(server);
    let (peer, uuid) = (p.peer, p.uuid);
    let submitted = server
        .with_world(move |world| {
            let subject = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(carrier).unwrap(),
            );
            manifold_server_state::script_host::requests::submit(
                world, peer, uuid, subject, component, name, args, false,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    assert_eq!(submitted, Ok(()), "{component}.{name}");
}

/// A claim of `quest` (its full id) by `p`.
fn claim(server: &mut Server, p: &mut P, quest: &str) {
    let mut args = Vec::new();
    support_text(&mut args, quest);
    request(server, p, "game:questbook", "claim", args);
    step(server, &mut [p], 5);
}

fn support_text(out: &mut Vec<u8>, s: &str) {
    let mut n = s.len() as u64;
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
    out.extend_from_slice(s.as_bytes());
}

fn text_at(b: &[u8], at: &mut usize) -> String {
    let n = support::varint(b, at) as usize;
    let s = String::from_utf8_lossy(&b[*at..*at + n]).into_owned();
    *at += n;
    s
}

/// A holder's book: what it has open, counted, done, and who may claim and has.
#[derive(Debug, Default)]
struct Book {
    open: BTreeMap<String, i64>,
    counts: BTreeMap<String, i64>,
    done: BTreeMap<String, i64>,
    eligible: BTreeMap<String, i64>,
    claimed: BTreeMap<String, i64>,
}

fn book(server: &mut Server, holder: u64) -> Book {
    let Some(b) = support::part_or_none(server, holder, "game:quest_progress--owner") else {
        return Book::default();
    };
    let at = &mut 0;
    let rows = |b: &[u8], at: &mut usize, tally: bool| {
        let n = support::varint(b, at);
        let mut out = BTreeMap::new();
        for _ in 0..n {
            let k = text_at(b, at);
            let v = support::int_at(b, at);
            if tally {
                let _kind = text_at(b, at);
            }
            out.insert(k, v);
        }
        out
    };
    Book {
        open: rows(&b, at, false),
        counts: rows(&b, at, true),
        done: rows(&b, at, false),
        eligible: rows(&b, at, false),
        claimed: rows(&b, at, false),
    }
}

/// How many of `item` the body's bag holds.
fn held(server: &mut Server, body: u64, item: &'static str) -> u64 {
    server
        .with_world(move |world| {
            manifold_server_state::items::query::count_on(
                world,
                Entity::from_bits(body).unwrap(),
                item,
                &manifold_item::ops::SectionSel::All,
            )
        })
        .unwrap()
        .unwrap_or(0)
}

/// The gold in the body's purse.
fn gold(server: &mut Server, body: u64) -> u64 {
    support::part_or_none(server, body, "patina-quests-gold:coin_purse--owner")
        .map(|b| support::varint(&b, &mut 0))
        .unwrap_or(0)
}

/// The drops on the ground: each one's item and count.
fn on_the_ground(server: &mut Server) -> Vec<(String, u64)> {
    server
        .with_world(|w| {
            let regs = w
                .resource::<manifold_server_state::items::ItemRegs>()
                .regs
                .clone();
            w.hecs_ref()
                .query::<&manifold_item::drop::ItemDrop>()
                .iter()
                .map(|(_, d)| {
                    (
                        regs.kind_key(d.stack.kind()).unwrap().to_string(),
                        u64::from(d.stack.count().get()),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
}

/// Put `items` in `name`'s bag.
fn give(server: &mut Server, name: &'static str, item: &'static str, n: u32) {
    let given = server
        .with_world(move |world| manifold_server_state::items::probe::give(world, name, item, n))
        .unwrap();
    eprintln!("given {name} {n} {item}: {given:?}");
}

/// Drop `stacks` beside `p` at once, and step until `p` has taken `want` of
/// `item` (or a while passes).
fn pick_up(server: &mut Server, p: &mut P, item: &'static str, stacks: &[u32], want: u64) {
    let at = support::position(server, p.body);
    for (i, n) in stacks.iter().enumerate() {
        let dx = if i % 2 == 0 { 1.0 } else { -1.0 };
        server
            .drop_items(item, *n, [at.x + dx, at.y, at.z + 0.3 * i as f32])
            .unwrap();
    }
    let body = p.body;
    for _ in 0..300 {
        step(server, &mut [p], 1);
        if held(server, body, item) >= want {
            break;
        }
    }
    step(server, &mut [p], 5);
    eprintln!(
        "picked: {item} held {}; problems {:?}",
        held(server, body, item),
        support::notices(server)
    );
}

/// A golem beside `p`, killed by `p`'s body.
fn kill_golem(server: &mut Server, p: &mut P) {
    let at = support::position(server, p.body);
    let golem = support::spawn(server, "frostcraft:ice_golem", at + glam::Vec3::X * 2.0);
    let golem = support::durable(server, golem);
    server.kill_as(golem, &p.client).unwrap();
    step(server, &mut [p], 10);
}

/// Move `p`'s body away from the others, so their drops are not theirs to take.
fn move_away(server: &mut Server, p: &mut P, by: f32) {
    let at = support::position(server, p.body);
    support::place(server, p.body, at + glam::Vec3::X * by);
    step(server, &mut [p], 3);
}

const FIRST: &str = "game:harvest/first_seeds";
const NEXT: &str = "game:harvest/night_gardener";

fn id_text(uuid: [u8; 16]) -> String {
    let h: String = uuid.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// Collecting (merged in a tick), completing and opening the next with the credit
/// of what is held, kills on the killer's side only, and claims: bread and coins,
/// once.
#[test]
fn a_player_collects_kills_and_claims() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    let mut bo = join(s, "bo");
    move_away(s, &mut bo, 30.0);
    step(s, &mut [&mut ada, &mut bo], 5);
    // Three petals in Ada's bag: Night Gardener's credit when it opens.
    give(s, "ada", "game:night_petal", 3);
    // Ada's book opened when she arrived: what requires nothing, nothing counted.
    let b = book(s, ada.body);
    assert!(b.open.contains_key(FIRST), "{b:?}");
    assert!(b.counts.is_empty(), "{b:?}");

    // Ten seeds in one tick, two stacks: one `happened`, ten counted.
    pick_up(s, &mut ada, "base:wheat_seeds", &[6, 4], 10);
    let b = book(s, ada.body);
    eprintln!("quests: after ten seeds {b:?}");
    assert_eq!(b.counts.get(&format!("{FIRST}/seeds")), Some(&10));

    // Six more: the sixteenth completes the first; the next opens, crediting the
    // petals Ada holds.
    pick_up(s, &mut ada, "base:wheat_seeds", &[6], 16);
    let b = book(s, ada.body);
    eprintln!("quests: after sixteen {b:?}");
    assert!(b.done.contains_key(FIRST), "{b:?}");
    assert!(b.open.contains_key(NEXT), "{b:?}");
    assert_eq!(b.counts.get(&format!("{NEXT}/petals")), Some(&3));

    // A golem Ada kills counts once; one Bo kills doesn't count for Ada.
    kill_golem(s, &mut ada);
    kill_golem(s, &mut bo);
    let b = book(s, ada.body);
    eprintln!("quests: after the golems {b:?}");
    assert_eq!(b.counts.get(&format!("{NEXT}/golem")), Some(&1));
    assert!(book(s, bo.body).counts.is_empty());

    // Five petals more: Night Gardener is done.
    pick_up(s, &mut ada, "game:night_petal", &[5], 8);
    let b = book(s, ada.body);
    assert!(b.done.contains_key(NEXT), "{b:?}");

    // The first claim: four bread, marked; a second gives nothing.
    claim(s, &mut ada, FIRST);
    assert_eq!(held(s, ada.body, "base:bread"), 4);
    let me = format!("{FIRST}/{}", id_text(ada.uuid));
    assert!(book(s, ada.body).claimed.contains_key(&me));
    claim(s, &mut ada, FIRST);
    assert_eq!(held(s, ada.body, "base:bread"), 4);
    // Night Gardener: the lantern and fifty gold in the purse.
    claim(s, &mut ada, NEXT);
    assert_eq!(held(s, ada.body, "game:moon_lantern"), 1);
    assert_eq!(gold(s, ada.body), 50);
    // Bo has done nothing: his claim gives nothing.
    claim(s, &mut bo, FIRST);
    assert_eq!(held(s, bo.body, "base:bread"), 0);
    eprintln!("quests: problems {:?}", support::notices(s));
    r.server.shutdown().unwrap();
    drop(r.tmp);
}

/// Another mod reports to the questbook through `realm.report` (a call between
/// mods): the errand counts it, and completes.
#[test]
fn a_report_from_another_mod_counts() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    step(s, &mut [&mut ada], 5);
    request(s, &ada, "patina-qreport:reporter", "visit", Vec::new());
    step(s, &mut [&mut ada], 5);
    let b = book(s, ada.body);
    eprintln!("quests: after a visit {b:?}");
    assert_eq!(b.counts.get("game:errands/visits/visit"), Some(&2));
    request(s, &ada, "patina-qreport:reporter", "visit", Vec::new());
    step(s, &mut [&mut ada], 5);
    let b = book(s, ada.body);
    assert!(b.done.contains_key("game:errands/visits"), "{b:?}");
    eprintln!("quests: problems {:?}", support::notices(s));
    r.server.shutdown().unwrap();
}

/// A claim the bag can't hold: the bread lands on the ground, the coins in the
/// purse.
#[test]
fn a_claim_the_bag_cant_hold_lands_on_the_ground() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    step(s, &mut [&mut ada], 5);
    pick_up(s, &mut ada, "game:wheat", &[1], 1);
    assert!(book(s, ada.body).done.contains_key("game:errands/chores"));
    // The other three slots full.
    give(s, "ada", "game:night_petal", 64);
    give(s, "ada", "game:night_petal", 64);
    give(s, "ada", "game:night_petal", 64);
    give(s, "ada", "game:wheat", 63);
    // The gives land in the next tick: the bag is full before the claim.
    step(s, &mut [&mut ada], 2);
    assert_eq!(held(s, ada.body, "game:night_petal"), 192);
    assert_eq!(held(s, ada.body, "game:wheat"), 64);
    claim(s, &mut ada, "game:errands/chores");
    step(s, &mut [&mut ada], 5);
    let ground = on_the_ground(s);
    eprintln!(
        "quests: on the ground {ground:?}; bag bread {}",
        held(s, ada.body, "base:bread")
    );
    assert_eq!(held(s, ada.body, "base:bread"), 0);
    assert!(
        ground.contains(&("base:bread".to_string(), 2)),
        "{ground:?}"
    );
    assert_eq!(gold(s, ada.body), 5);
    r.server.shutdown().unwrap();
}

/// A reward that fails (the currency grants no minting) undoes the whole claim:
/// no bread, no mark.
#[test]
fn a_failed_reward_undoes_the_whole_claim() {
    let mut r = rig(Setup {
        no_grant: true,
        ..Setup::default()
    });
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    step(s, &mut [&mut ada], 5);
    pick_up(s, &mut ada, "game:wheat", &[1], 1);
    assert!(book(s, ada.body).done.contains_key("game:errands/chores"));
    claim(s, &mut ada, "game:errands/chores");
    let b = book(s, ada.body);
    eprintln!(
        "quests: after a failed claim {b:?}; bread {}; problems {:?}",
        held(s, ada.body, "base:bread"),
        support::notices(s)
    );
    assert_eq!(held(s, ada.body, "base:bread"), 0);
    assert_eq!(gold(s, ada.body), 0);
    assert!(b.claimed.is_empty(), "{b:?}");
    r.server.shutdown().unwrap();
}

/// A party: it starts with its founder's progress, and the progress is the team's;
/// a member's pickup counts for it; who may claim is who was in it when it
/// completed, an offline member too, once back; a player who joined after can't;
/// leaving returns a player's own book, untouched.
#[test]
#[ignore = "waits on engine asks E9 (a write to a component inserted in the same run) and E10 (an Option field's data default)"]
fn a_partys_progress_is_its_own() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    let bo_id = Identity::seeded(202);
    let bo_client = s.join_as("bo", &bo_id).expect("bo joins");
    let mut bo = arrive(s, bo_client);
    let mut cy = join(s, "cy");
    move_away(s, &mut bo, 30.0);
    move_away(s, &mut cy, 60.0);
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    // Ada's own book, before the party.
    pick_up(s, &mut ada, "base:wheat_seeds", &[2], 2);
    let own = book(s, ada.body);
    assert_eq!(own.counts.get(&format!("{FIRST}/seeds")), Some(&2));

    let team = s
        .make_team("game:party", &[&ada.client, &bo.client])
        .unwrap();
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    let team_entity = s
        .with_world(move |w| {
            manifold_engine::entity_identity::resolve(w, team).map(|e| e.to_bits())
        })
        .unwrap()
        .expect("the team's entity");
    // Ada made it, so it has her progress: her two seeds, not Bo's nothing.
    let party = book(s, team_entity);
    eprintln!("quests: the new party's book {party:?}");
    assert_eq!(party.counts, own.counts, "{party:?}");
    assert!(party.eligible.is_empty(), "{party:?}");
    // Bo's pickup counts for the party: fourteen more complete it.
    pick_up(s, &mut bo, "base:wheat_seeds", &[14], 14);
    let party = book(s, team_entity);
    eprintln!("quests: the party's book {party:?}");
    assert!(party.done.contains_key(FIRST), "{party:?}");
    // Ada's own book is as it was.
    assert_eq!(book(s, ada.body).counts, own.counts);

    // Cy joins after: not his to claim. Bo leaves the server, comes back, claims.
    s.with_world(move |w| {
        let key = w
            .resource::<manifold_server_state::connection_set::ConnectionSet>()
            .get(cy.peer)
            .map(|e| e.persistent_uuid.0)
            .unwrap();
        manifold_engine::teams::join(w, Entity::from_bits(team_entity).unwrap(), key, 0)
            .map_err(|e| format!("{e:?}"))
    })
    .unwrap()
    .unwrap();
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    claim(s, &mut cy, FIRST);
    assert_eq!(held(s, cy.body, "base:bread"), 0);
    let party = book(s, team_entity);
    assert!(
        !party
            .eligible
            .contains_key(&format!("{FIRST}/{}", id_text(cy.uuid))),
        "{party:?}"
    );
    drop(bo);
    step(s, &mut [&mut ada, &mut cy], 20);
    let bo_client = s.join_as("bo", &bo_id).expect("bo comes back");
    let mut bo = arrive(s, bo_client);
    claim(s, &mut bo, FIRST);
    assert_eq!(held(s, bo.body, "base:bread"), 4);
    claim(s, &mut ada, FIRST);
    assert_eq!(held(s, ada.body, "base:bread"), 4);

    // Ada leaves: her own book again, untouched by the party's.
    s.with_world(move |w| {
        let key = w
            .resource::<manifold_server_state::connection_set::ConnectionSet>()
            .get(ada.peer)
            .map(|e| e.persistent_uuid.0)
            .unwrap();
        Ok::<bool, String>(manifold_engine::teams::leave(
            w,
            Entity::from_bits(team_entity).unwrap(),
            key,
            0,
        ))
    })
    .unwrap()
    .unwrap();
    step(s, &mut [&mut bo, &mut cy], 5);
    eprintln!("quests: problems {:?}", support::notices(s));
    r.server.shutdown().unwrap();
}

/// A restart keeps every count; a data edit that lowers a goal completes what is
/// already past it (1.14).
#[test]
fn a_restart_keeps_the_counts_and_a_lowered_goal_completes() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = write_all(tmp.path(), Setup::default());
    build_all(&dirs);
    let saves = tmp.path().join("saves");
    let ada_id = Identity::seeded(201);
    let mut s = serve(&dirs, &saves);
    let client = s.join_as("ada", &ada_id).expect("joins");
    let mut ada = arrive(&mut s, client);
    step(&mut s, &mut [&mut ada], 5);
    pick_up(&mut s, &mut ada, "base:wheat_seeds", &[10], 10);
    let before = book(&mut s, ada.body);
    assert_eq!(before.counts.get(&format!("{FIRST}/seeds")), Some(&10));
    drop(ada);
    s.shutdown().unwrap();

    // The same world again: every count kept.
    let mut s = serve(&dirs, &saves);
    let client = s.join_as("ada", &ada_id).expect("joins again");
    let mut ada = arrive(&mut s, client);
    step(&mut s, &mut [&mut ada], 5);
    let after = book(&mut s, ada.body);
    eprintln!("quests: after the restart {after:?}");
    assert_eq!(after.counts, before.counts, "every count kept");
    drop(ada);
    s.shutdown().unwrap();

    // Again, the chapter's first goal lowered to eight.
    write_quests(
        &dirs.quests,
        Setup {
            first_goal: Some(8),
            ..Setup::default()
        },
    );
    Session::open(
        &dirs.quests,
        &[
            dirs.gold.clone(),
            dirs.base.clone(),
            dirs.frost.clone(),
            dirs.pack.clone(),
        ],
    )
    .build()
    .unwrap_or_else(|e| panic!("the questbook compiles again: {e:#?}"));
    let mut s = serve(&dirs, &saves);
    let client = s.join_as("ada", &ada_id).expect("joins a third time");
    let mut ada = arrive(&mut s, client);
    step(&mut s, &mut [&mut ada], 5);
    // Her arrival follows the edit: ten is past eight.
    let b = book(&mut s, ada.body);
    eprintln!("quests: after the edit {b:?}");
    assert!(b.done.contains_key(FIRST), "{b:?}");
    eprintln!("quests: problems {:?}", support::notices(&mut s));
    s.shutdown().unwrap();
    let _ = QUESTS;
}
