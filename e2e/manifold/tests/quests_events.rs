//! Rung 13, stage 5: the engine's events a questbook hears, from the real engine
//! (engine stage 2). A body's components hear what the body picked up, with the
//! count it took (E5), and what its hit killed, with the victim's archetype (E3);
//! a realm's carrier hears a player come into the realm, with their lasting id
//! (E6).

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const MOD: &str = "patina-qev";
const PACK: &str = "patina-e2e-qev";

const MANIFEST: &str = r#"[package]
id = "patina-qev"
name = "patina-qev"
display_name = "Patina quest events"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qev.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// What a body took, raised on it: a tick's pickups of one kind arrive as one, their
// amounts summed (E4).
pub enum Got { picked(kind: Item, sum amount: int), other }

// On every body: what the engine says it took and what its hits killed.
component Tally {
    var taken = 0
    var kills = 0
    var golems = 0
    var heard = 0
    var total = 0

    pub event got(what: Got)

    on picked_up(item: Item, count: int) {
        taken += count
        emit got(.picked(item, amount: count))
    }

    on got(what: Got) {
        heard += 1
        match what {
            .picked(kind, amount) => { total += amount }
            .other => { }
        }
    }

    on killed(kind: Archetype?) {
        kills += 1
        if let victim = kind {
            if victim == @patina-qev:golem { golems += 1 }
        }
    }
}

// On the dungeons realm's carrier: who came in.
component Door {
    var came = 0
    var who = ""

    on player_entered_realm(player: Player) {
        came += 1
        who = player.id
    }
}
"#;

/// Three to a stack, so a pouch of one slot takes three of a drop of five. A petal
/// stacks to 64.
const SEED: &str = "[\n    ItemKind(id: \"patina-qev:seed\", components: { \"manifold:max_stack\": 3 }),\n    ItemKind(id: \"patina-qev:petal\", components: { \"manifold:max_stack\": 64 }),\n]\n";

const STATS: &str = r#"[
    Stat(id: "patina-qev:max_health", base: 20.0, min: 1.0, max: 1000.0),
    Stat(id: "patina-qev:health", kind: Resource(max: "patina-qev:max_health",
         on_max_change: KeepFraction), base: 20.0, min: 0.0, max: 1000.0),
]
"#;

const GOLEM: &str = r#"Archetype(id: "patina-qev:golem", persistence: Session, components: {
    "manifold-sim:position": (), "manifold-sim:yaw": (),
    "manifold-gameplay:stats": (base: { "patina-qev:max_health": 20.0 }),
    "manifold-gameplay:damage-receiver": (resource: "patina-qev:health",
        death: (corpse: Linger(ticks: 5), despawn: AfterCorpse)),
})
"#;

const DUNGEONS: &str =
    "Realm(id: \"patina-qev:dungeons\", home: \"patina-qev:hub\", player_components: [])\n";

const HUB: &str = "WorldKind(id: \"patina-qev:hub\", realm: \"patina-qev:dungeons\", \
     lifetime: Permanent, open: AtStart)\n";

const DOOR: &str = r#"ScopeComponents(
    id: "patina-qev:dungeons",
    scope: Realm("patina-qev:dungeons"),
    components: ["patina-qev:door"],
)
"#;

const POUCH: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-qev:pouch",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([
            (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
        ]),
        sections: [
            Section(name: "pouch", topology: List(1)),
        ],
        aliases: {},
    ),
]
"#;

/// What the ground is made of: the world's drop archetype.
const DROP: &str = r#"Archetype(id: "patina-e2e-qev:item_drop", persistence: Saved,
    spatial_layers: ["patina-e2e-qev:item"], bounds_radius: 0.25,
    components: { "manifold-sim:position": () })
"#;
const DROP_LAYER: &str = "SpatialLayer(id: \"patina-e2e-qev:item\")\n";
const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-qev:item_drop")),
]) ]
"#;

/// A client joined, with its body arrived: its connection id, lasting id and body.
fn join(server: &mut Server, name: &str) -> (Client, u64, [u8; 16], u64) {
    let mut client = server.join(name).expect("joins");
    let player = client.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        server.step_with(&mut [&mut client], 1).unwrap();
        body = support::body_of(server, player);
        if body.is_some() {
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
    (client, player, uuid, body.expect("a body"))
}

/// The realm carrier of `realm`, if it has one.
fn realm_carrier(server: &mut Server, realm: &'static str) -> Option<u64> {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .query::<&manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>>()
                .iter()
                .find(|(_, c)| {
                    c.get().0 == manifold_engine::scope_carrier::Scope::Realm(realm.into())
                })
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
}

/// The body's `Tally`: taken, kills, golems, `got`s heard, their total.
fn tally(server: &mut Server, body: u64) -> [i64; 5] {
    let bytes = support::part(server, body, &format!("{MOD}:tally"));
    let mut at = 0;
    [0; 5].map(|_| support::int_at(&bytes, &mut at))
}

/// A lasting id as `player.id` writes it.
fn uuid_text(id: [u8; 16]) -> String {
    let h: String = id.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

/// The probe mod and the players' pack, built, booted and served.
fn rig() -> (tempfile::TempDir, Server) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/events.pta", SCRIPT);
    write(&dir, "data/items/seed.ron", SEED);
    write(&dir, "data/stats/health.ron", STATS);
    write(&dir, "data/archetypes/golem.ron", GOLEM);
    write(&dir, "data/realms/dungeons.ron", DUNGEONS);
    write(&dir, "data/world_kinds/hub.ron", HUB);
    write(&dir, "data/scope_components/dungeons.ron", DOOR);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &[
            "patina-qev:tally",
            "\"manifold-item:container\": (layout: \"patina-e2e-qev:pouch\")",
            "\"manifold-item:collector\": (radius: Const(300))",
        ],
        true,
    );
    write(&pack, "data/container_layouts/pouch.ron", POUCH);
    write(&pack, "data/archetypes/item_drop.ron", DROP);
    write(&pack, "data/spatial-layers/item.ron", DROP_LAYER);
    write(&pack, "data/gameplay/config.update.ron", DROP_CONFIG);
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
    (tmp, server)
}

/// E4 through the engine: two drops taken in one tick are two pickups, raised
/// summed with equal values but their amounts; the body hears them as one, with
/// their total.
#[test]
fn a_ticks_pickups_are_heard_as_one() {
    let (_tmp, mut server) = rig();
    let (mut ada, _, _, body) = join(&mut server, "ada");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let at = support::position(&mut server, body);
    server
        .drop_items("patina-qev:petal", 2, [at.x + 1.0, at.y, at.z])
        .unwrap();
    server
        .drop_items("patina-qev:petal", 4, [at.x - 1.0, at.y, at.z])
        .unwrap();
    let mut seen = [0; 5];
    for _ in 0..300 {
        server.step_with(&mut [&mut ada], 1).unwrap();
        seen = tally(&mut server, body);
        if seen[0] >= 6 {
            break;
        }
    }
    server.step_with(&mut [&mut ada], 5).unwrap();
    let seen = tally(&mut server, body).max(seen);
    eprintln!(
        "summed: taken {}, `got` heard {} times, total {}",
        seen[0], seen[3], seen[4]
    );
    eprintln!("summed: problems: {:?}", support::notices(&mut server));
    server.shutdown().unwrap();
    assert_eq!(seen[0], 6, "both drops taken");
    assert_eq!((seen[3], seen[4]), (1, 6), "one `got`, with their total");
}

#[test]
fn a_body_hears_its_pickups_and_kills_and_a_realm_who_came_in() {
    let (_tmp, mut server) = rig();
    let (mut ada, peer, uuid, body) = join(&mut server, "ada");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let at = support::position(&mut server, body);

    // Five seeds beside her; her pouch holds one stack of three.
    server
        .drop_items("patina-qev:seed", 5, [at.x + 1.0, at.y, at.z])
        .unwrap();
    let mut taken = 0;
    for _ in 0..300 {
        server.step_with(&mut [&mut ada], 1).unwrap();
        taken = tally(&mut server, body)[0];
        if taken > 0 {
            break;
        }
    }
    server.step_with(&mut [&mut ada], 5).unwrap();
    let held = server
        .with_world(move |world| {
            manifold_server_state::items::query::count_on(
                world,
                manifold_ecs::Entity::from_bits(body).unwrap(),
                "patina-qev:seed",
                &manifold_item::ops::SectionSel::All,
            )
        })
        .unwrap();
    eprintln!("events: the body heard {taken} taken; its bag holds {held:?}");

    // A golem her hit kills.
    let golem = support::spawn(&mut server, "patina-qev:golem", at + glam::Vec3::X * 2.0);
    let golem = support::durable(&mut server, golem);
    server.kill_as(golem, &ada).unwrap();
    let mut heard = [0; 5];
    for _ in 0..20 {
        server.step_with(&mut [&mut ada], 1).unwrap();
        heard = tally(&mut server, body);
        if heard[1] > 0 {
            break;
        }
    }
    server.step_with(&mut [&mut ada], 3).unwrap();
    let heard = tally(&mut server, body).max(heard);
    eprintln!(
        "events: kills heard {}, golems among them {}",
        heard[1], heard[2]
    );

    // Ada into the dungeons realm.
    let door = realm_carrier(&mut server, "patina-qev:dungeons");
    eprintln!("events: the dungeons' carrier {door:?}");
    let moved = server
        .with_world(move |world| {
            let to = manifold_server_state::worlds::worlds_of_kind(world, "patina-qev:hub")
                .first()
                .copied()
                .ok_or("no hub world open")?;
            manifold_server_state::worlds::send_player(
                world,
                peer,
                to,
                Some(glam::Vec3::new(0.5, 20.0, 0.5)),
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    eprintln!("events: ada sent to the hub: {moved:?}");
    server.step_with(&mut [&mut ada], 20).unwrap();
    let door = door.or_else(|| realm_carrier(&mut server, "patina-qev:dungeons"));
    let (came, who) = match door {
        Some(door) => {
            let bytes = support::part(&mut server, door, &format!("{MOD}:door"));
            let mut at = 0;
            let came = support::int_at(&bytes, &mut at);
            let n = support::varint(&bytes, &mut at) as usize;
            (
                came,
                String::from_utf8_lossy(&bytes[at..at + n]).into_owned(),
            )
        }
        None => (-1, String::new()),
    };
    eprintln!("events: the door saw {came} come in, the last {who:?}");
    eprintln!("events: problems: {:?}", support::notices(&mut server));
    server.shutdown().unwrap();

    // E5: the count is what the body took, not the drop's five.
    assert_eq!(held, Some(3), "the pouch holds one stack of three");
    assert_eq!(taken, 3);
    // E3: one kill, the golem's kind named.
    assert_eq!(&heard[1..3], [1, 1]);
    // E6: Ada, by her lasting id, on the dungeons' carrier.
    assert_eq!(came, 1);
    assert_eq!(who, uuid_text(uuid));
}
