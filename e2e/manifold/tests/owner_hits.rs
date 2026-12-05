//! An entity's owner, and an exact hit a script deals, end to end in a headless
//! Manifold server [owner-hits, 2026-12-05]:
//!
//! - `an_entitys_owner_is_the_engines_own` (`entity.owner`, decided by the owner
//!   2026-11-15): a thing a script spawns as a player's (`owner: p`) reads that
//!   player as its `owner`, from the engine's entity row; one a script spawns as its
//!   mod's, and one the world put there, read `none`. The engine's own record of each
//!   says the same.
//! - `a_scripts_exact_hit_is_heard_on_its_region` (P5, the owner's decision of
//!   2026-12-04): `entity.damage(…, region: @base:head)` is an exact hit
//!   (`EntityOp::DealHit`). base-vitals' `Health` re-raises the hit
//!   (`on health.hit(region:, by:, killed:)`) with the region's key, who dealt it and
//!   whether it killed; damage with no region raises none.

mod support;

use manifold_ecs::Entity;
use manifold_engine::entity_identity::Owner;
use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, base_packs, home, ints, player_pack, write};

/// Each entity that carries part `key`, with its bytes.
fn carrying(server: &mut Server, key: &str) -> Vec<(u64, Vec<u8>)> {
    let id = patina_manifold::decls::type_id(key);
    server
        .with_world(move |world| {
            let mut found: Vec<(u64, Vec<u8>)> = world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter_map(|(e, bag)| bag.get_bytes(id).map(|b| (Entity(e).to_bits(), b.to_vec())))
                .collect();
            found.sort();
            found
        })
        .unwrap()
}

/// Who the engine says owns `entity`.
fn owner_of(server: &mut Server, entity: u64) -> Option<Owner> {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_engine::entity_identity::EntityOwner>(
                    Entity::from_bits(entity).unwrap().0,
                )
                .map(|o| o.owner.clone())
                .ok()
        })
        .unwrap()
}

/// The player whose body `body` is, by their lasting id.
fn player_of(server: &mut Server, body: u64) -> [u8; 16] {
    server
        .with_world(move |world| {
            let body = Entity::from_bits(body).unwrap().0;
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_entity == Some(body))
                .map(|e| e.persistent_uuid.0)
        })
        .unwrap()
        .expect("a connected player")
}

/// Ada joined to a served session of `test`: the server, her client, her body.
fn serve(test: ModTest, saves: &std::path::Path) -> (Server, manifold_mod_test::Client, u64) {
    let booted = test.boot().expect("the mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development().saves_in(saves))
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|id| support::body_of(&mut server, id));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    (server, ada, body.expect("ada's body"))
}

// ---- entity.owner -------------------------------------------------------------------

const OWNERS: &str = "patina-owners";
const OWNERS_PACK: &str = "patina-e2e-owners";
const POST_PUBLIC: &str = "patina-owners:post--public";

const POSTS: &str = r#"// On every player's body: once, a post spawned as each player's, and one as the mod's.
component Builder {
    sync var runs = 0

    on every 1s {
        if world.players.count == 0 { return }
        runs += 1
        if runs == 1 {
            for p in world.players {
                world.spawn(@patina-owners:post, at: entity.position + 2m * .north, owner: p)
            }
            world.spawn(@patina-owners:post, at: entity.position + 2m * .south)
        }
    }
}

// Each second, who owns it: a player (and whether they are here), or nobody.
component Post {
    sync var reads = 0
    sync var owned = 0
    sync var online = 0
    sync var nobody = 0

    on every 1s {
        reads += 1
        if let p = entity.owner {
            owned += 1
            if p.online { online += 1 }
        } else {
            nobody += 1
        }
    }
}
"#;

#[test]
fn an_entitys_owner_is_the_engines_own() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(OWNERS);
    write(
        &dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{OWNERS}\"
name = \"{OWNERS}\"
display_name = \"Patina owners\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"patina_owners.component.wasm\"
data_format = 1

[permissions]
uses = [\"world.manage\", \"entity.others\", \"entity.spawn\"]

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &dir,
        "data/archetypes/post.ron",
        &format!(
            "Archetype(id: \"{OWNERS}:post\", persistence: Session,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"{OWNERS}:post\": (),
        \"{POST_PUBLIC}\": (),
    }})
"
        ),
    );
    write(&dir, "scripts/posts.pta", POSTS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(OWNERS_PACK);
    player_pack(
        &pack,
        OWNERS_PACK,
        &["patina-owners:builder", "patina-owners:builder--public"],
        true,
    );
    let test = ModTest::at(&dir).with_dev_mod(&pack);
    let (mut server, mut ada, body) = serve(test, &tmp.path().join("saves"));
    let player = player_of(&mut server, body);
    // A post the world puts there: nobody's but the world's.
    let at = support::position(&mut server, body) + glam::Vec3::new(3.0, 0.0, 0.0);
    let placed = support::spawn(&mut server, &format!("{OWNERS}:post"), at);
    let rate = support::tick_rate(&mut server);
    server.step_with(&mut [&mut ada], 5 * rate).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "no run failed: {problems:#?}");

    let posts = carrying(&mut server, POST_PUBLIC);
    assert_eq!(posts.len(), 3, "two spawned, one placed: {posts:?}");
    let mut seen = Vec::new();
    for (post, bytes) in &posts {
        let owner = owner_of(&mut server, *post);
        let values = ints(bytes);
        let [reads, owned, online, nobody, ..] = values[..] else {
            panic!("four values: {bytes:?}");
        };
        assert!(reads >= 3, "{owner:?}: read {reads} times");
        match owner {
            Some(Owner::Player(id)) => {
                assert_eq!(
                    id, player,
                    "the post spawned as ada's is hers in the engine"
                );
                assert_eq!(
                    (owned, online, nobody),
                    (reads, reads, 0),
                    "ada's post reads her as its owner, here"
                );
                seen.push("player");
            }
            Some(Owner::World) => {
                assert_eq!(*post, placed);
                assert_eq!((owned, nobody), (0, reads), "the world's post: none");
                seen.push("world");
            }
            Some(Owner::Mod(m)) => {
                assert_eq!(m, OWNERS);
                assert_eq!((owned, nobody), (0, reads), "the mod's post: none");
                seen.push("mod");
            }
            None => panic!("post {post} records no owner"),
        }
    }
    seen.sort();
    assert_eq!(seen, ["mod", "player", "world"]);
    server.shutdown().unwrap();
}

// ---- an exact hit, re-raised by base-vitals' Health ---------------------------------

const ARENA: &str = "patina-e2e-strikes";
const ARENA_PACK: &str = "patina-e2e-strikes-things";

const DUMMY: &str = r#"// A training dummy that strikes itself on each use, and counts what Health hears.
component Dummy {
    needs health: Health
    needs vitals: Vitals
    sync var uses = 0
    sync var heads = 0
    sync var torsos = 0
    sync var by_user = 0
    sync var by_world = 0
    sync var kills = 0
    sync var damaged = 0

    on use(user: Entity) {
        uses += 1
        if uses == 1 {
            entity.damage(5.0, kind: @base:harm, by: user, region: @base:head)
        } else if uses == 2 {
            entity.damage(5.0, kind: @base:harm, region: @base:torso)
        } else if uses == 3 {
            entity.damage(5.0, kind: @base:harm, by: user)
        } else {
            entity.damage(20.0, kind: @base:harm, by: user, region: @base:head)
        }
    }

    on health.hit(region: HitRegion, by: Entity?, killed: bool) {
        if region == @base:head { heads += 1 }
        if region == @base:torso { torsos += 1 }
        if let who = by {
            if who != entity { by_user += 1 }
        } else {
            by_world += 1
        }
        if killed { kills += 1 }
    }

    on vitals.damaged(amount: float, by: Entity?, left: float) {
        damaged += 1
    }
}
"#;

#[test]
fn a_scripts_exact_hit_is_heard_on_its_region() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let arena = tmp.path().join(ARENA);
    write(
        &arena,
        "mod.toml",
        &format!(
            "[package]
id = \"{ARENA}\"
name = \"{ARENA}\"
display_name = \"{ARENA}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"strikes.component.wasm\"
data_format = 1

[deps]
base-vitals = \"^0.1.2\"
base-humanoid = \"^0.1\"

[permissions]
uses = [\"gameplay.damage\", \"entity.others\"]

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(&arena, "scripts/dummy.pta", DUMMY);
    let base = base_packs(&["base-vitals", "base-humanoid"]);
    let mut session = Session::open(&arena, &base);
    session
        .build()
        .unwrap_or_else(|e| panic!("the arena builds against base-vitals: {e:#?}"));

    let players = tmp.path().join(ARENA_PACK);
    player_pack(&players, ARENA_PACK, &[], false);
    write(
        &players,
        "data/archetypes/dummy.ron",
        &format!(
            "Archetype(id: \"{ARENA_PACK}:dummy\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"manifold-gameplay:stats\": (base: {{ \"base:max_health\": 20.0 }}),
        \"manifold-gameplay:damage-receiver\": (resource: \"base:health\",
            death: (corpse: Linger(ticks: 400), despawn: AfterCorpse)),
        \"base:health\": (),
        \"base:health--settings\": (),
        \"{ARENA}:dummy\": (),
        \"{ARENA}:dummy--public\": (),
    }})
"
        ),
    );
    let mut test = ModTest::at(&arena);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let (mut server, mut ada, body) = serve(test.with_dev_mod(&players), &tmp.path().join("saves"));
    let at = support::position(&mut server, body);
    let dummy = support::spawn(&mut server, &format!("{ARENA_PACK}:dummy"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let public = |server: &mut Server| {
        ints(&support::part(
            server,
            dummy,
            &format!("{ARENA}:dummy--public"),
        ))
    };

    // [uses, heads, torsos, by_user, by_world, kills, damaged]
    let mut got = Vec::new();
    for _ in 0..4 {
        support::use_entity(&mut server, body, dummy);
        server.step_with(&mut [&mut ada], 4).unwrap();
        got.push(public(&mut server));
    }
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    assert_eq!(
        got,
        [
            // A head shot by ada: 20 to 15.
            vec![1, 1, 0, 1, 0, 0, 1],
            // A torso shot by nobody: 15 to 10.
            vec![2, 1, 1, 1, 1, 0, 2],
            // Area damage by ada: damaged, and no hit.
            vec![3, 1, 1, 1, 1, 0, 3],
            // A head shot that kills.
            vec![4, 2, 1, 2, 1, 1, 4],
        ],
        "what Health re-raised after each strike"
    );
    server.shutdown().unwrap();
}
