//! Rung 13, after stage 4: what a run on the realm's carrier (the default world)
//! reaches of a player whose body is in another world of the realm, before the
//! questbook depends on it (`specs/rung-13.answers.md`, after stage 4). Prints its
//! findings; asserts only what the probe stands on.
//!
//! - the body found again by its lasting id (`var kept: Entity?`), and the sender's
//!   body as a request finds it;
//! - a component on that body read and changed by a call;
//! - its bag counted (`player.inventory.count`);
//! - a component of the mod added to a team's entity from the guest
//!   (`team.add(TeamMark)`).

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const MOD: &str = "patina-qworld";
const PACK: &str = "patina-e2e-qworld";

const MANIFEST: &str = r#"[package]
id = "patina-qworld"
name = "patina-qworld"
display_name = "Patina quest worlds probe"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qworld.component.wasm"
data_format = 1

[permissions]
uses = ["container.access", "item.edit"]

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// The realm carrier's probe: what it reaches of a body in another world.
component RealmProbe {
    var steps = 0
    var marks_seen = -1
    var bag = -1
    var kept: Entity? = none

    // The sender's body, kept by its lasting id.
    on request keep(player: Player) {
        let body: Entity = player
        kept = body
        steps += 1
    }

    on request reach(player: Player with BodyProbe) {
        // The body as the request found it: a call that changes it, and a read.
        player.BodyProbe.mark(by: 1)
        // The body found again by its lasting id.
        if let body: Entity with BodyProbe = kept {
            body.BodyProbe.mark(by: 10)
            marks_seen = body.BodyProbe.marks
        }
        // The bag.
        bag = player.inventory.count(@patina-qworld:seed)
        // A component of the mod's added to a team's entity.
        if let team = player.team(Party) { team.add(TeamMark) }
        steps += 10
    }
}

// On every body, by the pack's archetype.
component BodyProbe {
    var marks = 5
    pub fn mark(by: int) { marks += by }
}

// The team kind's component.
component Party {
    var founded = 0
}

// What the realm's run adds to a team's entity.
component TeamMark {
    sync(owner) var marks = 7
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-qworld:realm",
    scope: Realm("manifold:default"),
    components: ["patina-qworld:realm_probe"],
)
"#;

const PARTY: &str = "(id: \"patina-qworld:party\", allied: true)\n";

/// A second world of the default realm, open from the start.
const FIELDS: &str =
    "WorldKind(id: \"patina-qworld:fields\", lifetime: Permanent, open: AtStart)\n";

const SEED: &str =
    "[ ItemKind(id: \"patina-qworld:seed\", components: { \"manifold:max_stack\": 64 }) ]\n";

const POUCH: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-qworld:pouch",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([
            (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
            (principal: Anyone, allow: [Deposit]),
        ]),
        sections: [
            Section(name: "pouch", topology: List(4)),
        ],
        aliases: {},
    ),
]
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
    write(&dir, "data/world_kinds/fields.ron", FIELDS);
    write(&dir, "data/items/seed.ron", SEED);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the probe compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &[
            "patina-qworld:body_probe",
            "\"manifold-item:container\": (layout: \"patina-e2e-qworld:pouch\")",
        ],
        true,
    );
    write(&pack, "data/container_layouts/pouch.ron", POUCH);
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

/// The world space an entity is in.
fn space_of(server: &mut Server, entity: u64) -> Option<String> {
    server
        .with_world(move |world| {
            let e = Entity::from_bits(entity)?;
            world
                .hecs_ref()
                .get::<&manifold_engine::InWorldSpace>(e.0)
                .ok()
                .map(|s| format!("{:?}", s.0))
        })
        .unwrap()
}

/// A request to the carrier's `RealmProbe`, from `peer`.
fn request(server: &mut Server, carrier: u64, peer: u64, uuid: [u8; 16], name: &'static str) {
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
                "patina-qworld:realm_probe",
                name,
                Vec::new(),
                false,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    eprintln!("probe: request `{name}` to the carrier: {submitted:?}");
}

#[test]
fn a_realm_run_reaches_a_body_in_another_world() {
    let mut r = rig();
    let (mut ada, peer, uuid, body) = join(&mut r.server, "ada");
    r.server.step_with(&mut [&mut ada], 5).unwrap();
    let carrier = realm_carrier(&mut r.server);
    eprintln!(
        "probe: the carrier #{carrier} is in space {:?}; ada's body #{body} in {:?}",
        space_of(&mut r.server, carrier),
        space_of(&mut r.server, body)
    );

    // Ada into the realm's second world.
    let moved = r
        .server
        .with_world(move |world| {
            let to = manifold_server_state::worlds::worlds_of_kind(world, "patina-qworld:fields")
                .first()
                .copied()
                .ok_or("no fields world open")?;
            manifold_server_state::worlds::send_player(
                world,
                peer,
                to,
                Some(glam::Vec3::new(0.5, 20.0, 0.5)),
            )
            .map_err(|e| format!("{e:?}"))?;
            Ok::<_, String>(format!("{to:?}"))
        })
        .unwrap();
    eprintln!("probe: ada sent to the fields: {moved:?}");
    r.server.step_with(&mut [&mut ada], 20).unwrap();
    let body = support::body_of(&mut r.server, peer).unwrap_or(body);
    eprintln!(
        "probe: ada's body #{body} now in space {:?}; the carrier in {:?}",
        space_of(&mut r.server, body),
        space_of(&mut r.server, carrier)
    );

    // Three seeds in her pouch, and a party with her in it.
    let given = r
        .server
        .with_world(|world| {
            manifold_server_state::items::probe::give(world, "ada", "patina-qworld:seed", 3)
        })
        .unwrap();
    eprintln!("probe: three seeds given: {given:?}");
    let team = r
        .server
        .with_world(move |world| {
            let team = manifold_engine::teams::create(
                world,
                &["patina-qworld:party"],
                manifold_engine::teams::TeamScope::Experience,
            )
            .map_err(|e| format!("{e:?}"))?;
            manifold_engine::teams::join(world, team, uuid, 0).map_err(|e| format!("{e:?}"))?;
            Ok::<_, String>(team.to_bits())
        })
        .unwrap();
    eprintln!("probe: a party with ada: {team:?}");
    r.server.step_with(&mut [&mut ada], 5).unwrap();
    let team = team.expect("the team is made");
    eprintln!(
        "probe: the team's entity #{team} is in space {:?}",
        space_of(&mut r.server, team)
    );

    request(&mut r.server, carrier, peer, uuid, "keep");
    r.server.step_with(&mut [&mut ada], 5).unwrap();
    request(&mut r.server, carrier, peer, uuid, "reach");
    r.server.step_with(&mut [&mut ada], 10).unwrap();

    let probe = support::part(&mut r.server, carrier, &format!("{MOD}:realm_probe"));
    let mut at = 0;
    let steps = support::int_at(&probe, &mut at);
    let marks_seen = support::int_at(&probe, &mut at);
    let bag = support::int_at(&probe, &mut at);
    let marks = support::part_or_none(&mut r.server, body, &format!("{MOD}:body_probe"))
        .map(|b| support::int_at(&b, &mut 0));
    let mark_on_team =
        support::part_or_none(&mut r.server, team, &format!("{MOD}:team_mark--owner"))
            .map(|b| support::int_at(&b, &mut 0));
    let held = r
        .server
        .with_world(move |world| {
            manifold_server_state::items::query::count_on(
                world,
                Entity::from_bits(body).unwrap(),
                "patina-qworld:seed",
                &manifold_item::ops::SectionSel::All,
            )
        })
        .unwrap();
    eprintln!("probe: steps {steps} (keep 1, reach 10)");
    eprintln!(
        "probe: the body's marks {marks:?} (5, +1 by the sender's body, +10 by the kept id); \
         read back by the kept id: {marks_seen}"
    );
    eprintln!("probe: the bag counted {bag} (the engine says it holds {held:?})");
    eprintln!("probe: TeamMark on the team's entity: {mark_on_team:?}");
    eprintln!("probe: problems: {:?}", support::notices(&mut r.server));
    r.server.shutdown().unwrap();
}
