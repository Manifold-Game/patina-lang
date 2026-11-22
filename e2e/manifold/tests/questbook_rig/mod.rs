//! The questbook's end-to-end rig, shared by `questbook.rs` and
//! `questbook_load.rs`: the mods and packs written and built in a temporary
//! folder, a development session serving them, and the helpers the tests read and
//! drive it with.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};

use crate::support::{self, Session, player_pack, write};

pub const PACK: &str = "patina-e2e-quests";
pub const QUESTS: &str = "game";

pub const BASE_MANIFEST: &str = r#"[package]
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

pub const BASE_ITEMS: &str = r#"[
    ItemKind(id: "base:wheat_seeds", components: { "manifold:max_stack": 64 }),
    ItemKind(id: "base:bread", components: { "manifold:max_stack": 16 }),
]
"#;

pub const FROST_MANIFEST: &str = r#"[package]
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

pub const FROST_STATS: &str = r#"[
    Stat(id: "frostcraft:max_health", base: 20.0, min: 1.0, max: 1000.0),
    Stat(id: "frostcraft:health", kind: Resource(max: "frostcraft:max_health",
         on_max_change: KeepFraction), base: 20.0, min: 0.0, max: 1000.0),
]
"#;

pub const GOLEM: &str = r#"Archetype(id: "frostcraft:ice_golem", persistence: Session, components: {
    "manifold-sim:position": (), "manifold-sim:yaw": (),
    "manifold-gameplay:stats": (base: { "frostcraft:max_health": 20.0 }),
    "manifold-gameplay:damage-receiver": (resource: "frostcraft:health",
        death: (corpse: Linger(ticks: 5), despawn: AfterCorpse)),
})
"#;

/// Four slots, which the questbook's calls reach (`container.access`).
pub const POUCH: &str = r#"[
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

pub const DROP: &str = r#"Archetype(id: "patina-e2e-quests:item_drop", persistence: Saved,
    spatial_layers: ["patina-e2e-quests:item"], bounds_radius: 0.25,
    components: { "manifold-sim:position": () })
"#;
pub const DROP_LAYER: &str = "SpatialLayer(id: \"patina-e2e-quests:item\")\n";
pub const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-quests:item_drop")),
]) ]
"#;

/// Another mod that reports to the questbook, through base-quests' stream: a visit,
/// two at a time, keyed by the questbook's tag (`@game:tag/visits`, Q11), so it
/// depends on the questbook's mod.
pub const REPORTER_MANIFEST: &str = r#"[package]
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
base-quests = "^0.3"
game = "^0.1"

[runtime]
memory = "scratch"
"#;

pub const REPORTER: &str = r#"// On the realm's carrier: tells the questbook a player visited.
component Reporter {
    var pings = 0

    on request visit(player: Player) {
        player.realm.Happenings.report(player, key: @game:tag/visits, amount: 2)
    }

    // The same request with no call between mods: what a visit's call is measured
    // against (questbook_load.rs).
    on request ping(player: Player) {
        pings += 1
    }
}
"#;

pub const REPORTER_REALM: &str = r#"ScopeComponents(
    id: "patina-qreport:realm",
    scope: Realm("manifold:default"),
    components: ["patina-qreport:reporter"],
)
"#;

/// How the rig is put together.
#[derive(Clone, Copy, Default)]
pub struct Setup {
    /// The chores' rewards end with one of the rig's own kind, [`REFUSED`], whose
    /// giving fails the run: the claim it is part of is undone. (A body without a purse
    /// can't be it: the questbook checks `to.CoinPurse` against the body, which
    /// carries one; nor can zero coins, a mint Patina makes without the engine.)
    pub refused: bool,
    /// The harvest's first goal, in place of the example's 16.
    pub first_goal: Option<u32>,
    /// A chapter of its own (`data/chapters/load.ron`) in place of the example's and
    /// the errands: the load test's.
    pub chapter: Option<&'static str>,
}

pub struct Rig {
    pub server: Server,
    pub tmp: tempfile::TempDir,
}

/// The mods and packs, built in the rig's folder; the base library's packs from its
/// checkout.
#[derive(Clone)]
pub struct Dirs {
    pub quests: PathBuf,
    /// The base library's packs the questbook builds on (base-quests' stream,
    /// base-teams' party, base-items' purse) and every pack they need.
    pub library: Vec<PathBuf>,
    /// The seeds and the bread (`base-e2e-items`).
    pub base: PathBuf,
    pub frost: PathBuf,
    pub pack: PathBuf,
    pub reporter: PathBuf,
}

/// Where the example's chapters go in the questbook's mod: `data/quests/` is base-quests'
/// (its own copy of this questbook, base-lib-4, declares `Chapter in "quests/"`, and a
/// data folder has one owner), so the example's are moved beside it.
pub const CHAPTERS: &str = "data/chapters";

/// A reward kind of the rig's own (`Setup::refused`), added the way a mod adds one:
/// its giving writes a place outside an empty list, which fails the run.
pub const REFUSED: &str = r#"pub struct Refused: QuestReward {
    at: int = 0

    fn give(to: Player, choice: int?) acts {
        var none: [int] = []
        none[at] = 1
    }
}
"#;

/// The questbook's mod: the test mod's folder, the example's scripts, and its
/// chapter under [`CHAPTERS`] (its first goal changed when `first_goal` says).
pub fn write_quests(dir: &Path, setup: Setup) {
    support::copy_sources("patina-quests", dir);
    let example = support::repo().join("examples/scripts/11-questbook");
    for e in std::fs::read_dir(&example).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "pta") {
            std::fs::copy(&p, dir.join("scripts").join(e.file_name())).unwrap();
        }
    }
    let quests = dir.join("scripts/quests.pta");
    let script = std::fs::read_to_string(&quests).unwrap();
    let declared = "pub data Chapter in \"quests/\"";
    assert!(script.contains(declared), "{script}");
    std::fs::write(
        &quests,
        script.replace(declared, "pub data Chapter in \"chapters/\""),
    )
    .unwrap();
    // A restart writes the mod again over the one it ran.
    if dir.join(CHAPTERS).exists() {
        std::fs::remove_dir_all(dir.join(CHAPTERS)).unwrap();
    }
    std::fs::rename(dir.join("data/quests"), dir.join(CHAPTERS)).unwrap();
    let mut chapter = std::fs::read_to_string(example.join("harvest.quest.ron")).unwrap();
    if let Some(goal) = setup.first_goal {
        chapter = chapter.replace(
            "Collect(item: \"base:wheat_seeds\", count: 16)",
            &format!("Collect(item: \"base:wheat_seeds\", count: {goal})"),
        );
    }
    let errands = dir.join(CHAPTERS).join("errands.ron");
    if setup.refused {
        write(dir, "scripts/refused.pta", REFUSED);
        let own = std::fs::read_to_string(&errands).unwrap();
        let coins = "(id: \"coins\", kind: CoinReward(amount: 5))]";
        assert!(own.contains(coins), "{own}");
        let refused = "(id: \"coins\", kind: CoinReward(amount: 5)),\n                   \
                       (id: \"refused\", kind: Refused(at: 0))]";
        std::fs::write(&errands, own.replace(coins, refused)).unwrap();
    }
    match setup.chapter {
        Some(own) => {
            std::fs::remove_file(&errands).unwrap();
            write(dir, &format!("{CHAPTERS}/load.ron"), own);
        }
        None => write(dir, &format!("{CHAPTERS}/harvest.ron"), &chapter),
    }
}

impl Dirs {
    /// What the questbook is built and loaded with.
    pub fn quests_with(&self) -> Vec<PathBuf> {
        let mut with = self.library.clone();
        with.extend([self.base.clone(), self.frost.clone(), self.pack.clone()]);
        with
    }
}

pub fn write_all(root: &Path, setup: Setup) -> Dirs {
    let dirs = Dirs {
        quests: root.join("game"),
        library: support::base_packs(&["base-quests", "base-teams", "base-items"]),
        base: root.join("base-e2e-items"),
        frost: root.join("frostcraft-e2e"),
        pack: root.join(PACK),
        reporter: root.join("patina-qreport"),
    };
    write(&dirs.base, "mod.toml", BASE_MANIFEST);
    write(&dirs.base, "data/items/base.ron", BASE_ITEMS);
    write(&dirs.frost, "mod.toml", FROST_MANIFEST);
    write(&dirs.frost, "data/stats/health.ron", FROST_STATS);
    write(&dirs.frost, "data/archetypes/ice_golem.ron", GOLEM);
    // The body carries base-quests' stream, the questbook's progress, base-items'
    // purse, a pouch and a collector.
    let body = [
        "base:happenings",
        "game:quest_progress",
        "game:quest_progress--owner",
        "base:coin_purse",
        "base:coin_purse--owner",
        "\"manifold-item:container\": (layout: \"patina-e2e-quests:pouch\")",
        // 5 m: a drop comes to rest on the floor's top, about 3 m above where a body
        // spawns in it (the others stand 30 m and more away).
        "\"manifold-item:collector\": (radius: Const(500))",
    ];
    player_pack(&dirs.pack, PACK, &body, true);
    // Its body replaces base-player's designation of the player (base-quests needs
    // base-player), so it builds on it, and on the packs whose keys it names (its
    // drop archetype patched after base-items').
    support::players_on_base(&dirs.pack, &["base-quests", "base-items"]);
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

pub fn build_all(dirs: &Dirs) {
    Session::open(&dirs.quests, &dirs.quests_with())
        .build()
        .unwrap_or_else(|e| panic!("the questbook compiles: {e:#?}"));
    let mut reporter_with = dirs.quests_with();
    reporter_with.push(dirs.quests.clone());
    Session::open(&dirs.reporter, &reporter_with)
        .build()
        .unwrap_or_else(|e| panic!("the reporter compiles: {e:#?}"));
}

pub fn serve(dirs: &Dirs, saves: &Path) -> Server {
    let mut test = ModTest::at(&dirs.quests);
    for d in &dirs.library {
        test = test.with_dev_mod(d);
    }
    let booted = test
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

pub fn rig(setup: Setup) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = write_all(tmp.path(), setup);
    build_all(&dirs);
    let server = serve(&dirs, &tmp.path().join("saves"));
    Rig { server, tmp }
}

/// A player in the rig: their client, connection, lasting id and body.
pub struct P {
    pub client: Client,
    pub peer: u64,
    pub uuid: [u8; 16],
    pub body: u64,
}

pub fn arrive(server: &mut Server, mut client: Client) -> P {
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

pub fn join(server: &mut Server, name: &str) -> P {
    let client = server.join(name).expect("joins");
    arrive(server, client)
}

pub fn step(server: &mut Server, ps: &mut [&mut P], ticks: u32) {
    let mut clients: Vec<&mut Client> = ps.iter_mut().map(|p| &mut p.client).collect();
    server.step_with(&mut clients, ticks).unwrap();
}

pub fn realm_carrier(server: &mut Server) -> u64 {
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
pub fn request(
    server: &mut Server,
    p: &P,
    component: &'static str,
    name: &'static str,
    args: Vec<u8>,
) {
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
pub fn claim(server: &mut Server, p: &mut P, quest: &str) {
    let mut args = Vec::new();
    support_text(&mut args, quest);
    request(server, p, "game:questbook", "claim", args);
    step(server, &mut [p], 5);
}

pub fn support_text(out: &mut Vec<u8>, s: &str) {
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

pub fn text_at(b: &[u8], at: &mut usize) -> String {
    let n = support::varint(b, at) as usize;
    let s = String::from_utf8_lossy(&b[*at..*at + n]).into_owned();
    *at += n;
    s
}

/// A holder's book: what it has open, counted, done, and who may claim and has.
#[derive(Debug, Default)]
pub struct Book {
    pub open: BTreeMap<String, i64>,
    pub counts: BTreeMap<String, i64>,
    pub done: BTreeMap<String, i64>,
    pub eligible: BTreeMap<String, i64>,
    pub claimed: BTreeMap<String, i64>,
}

pub fn book(server: &mut Server, holder: u64) -> Book {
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
pub fn held(server: &mut Server, body: u64, item: &'static str) -> u64 {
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

/// The coins in the body's purse (base-items').
pub fn gold(server: &mut Server, body: u64) -> u64 {
    support::part_or_none(server, body, "base:coin_purse--owner")
        .map(|b| support::varint(&b, &mut 0))
        .unwrap_or(0)
}

/// The drops on the ground: each one's item and count.
pub fn on_the_ground(server: &mut Server) -> Vec<(String, u64)> {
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
pub fn give(server: &mut Server, name: &'static str, item: &'static str, n: u32) {
    let given = server
        .with_world(move |world| manifold_server_state::items::probe::give(world, name, item, n))
        .unwrap();
    eprintln!("given {name} {n} {item}: {given:?}");
}

/// Drop `stacks` beside `p` at once, and step until `p` has taken `want` of
/// `item` (or a while passes).
pub fn pick_up(server: &mut Server, p: &mut P, item: &'static str, stacks: &[u32], want: u64) {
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
pub fn kill_golem(server: &mut Server, p: &mut P) {
    let at = support::position(server, p.body);
    let golem = support::spawn(server, "frostcraft:ice_golem", at + glam::Vec3::X * 2.0);
    let golem = support::durable(server, golem);
    server.kill_as(golem, &p.client).unwrap();
    step(server, &mut [p], 10);
}

/// Move `p`'s body away from the others, so their drops are not theirs to take.
pub fn move_away(server: &mut Server, p: &mut P, by: f32) {
    let at = support::position(server, p.body);
    support::place(server, p.body, at + glam::Vec3::X * by);
    step(server, &mut [p], 3);
}

pub const FIRST: &str = "game:harvest/first_seeds";
pub const NEXT: &str = "game:harvest/night_gardener";

pub fn id_text(uuid: [u8; 16]) -> String {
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
