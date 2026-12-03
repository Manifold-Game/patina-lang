//! TIER-2 A2 end to end, in a headless Manifold server with a viewing player's machine:
//! what a player may do (`player.may`, `player.is_admin`, `player.limit`), asked by the
//! server and, for its own player, by client code (`me.may`). One mod, written here,
//! declaring a node every player holds, one only admins hold, and a limit.
//!
//! The player joins as a player; the test then makes it an admin through the engine's
//! own permission table, and both sides see the change. Client code also puts up a
//! notice (TIER-2 A3), once, and its frame goes on past it.

mod support;

use manifold_engine::PermissionLevel;
use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_server_state::connection_permission::ConnectionPermission;
use support::{Session, player_pack, write};

const MOD: &str = "patina-perms";
const PACK: &str = "patina-e2e-perms";
const DT: f32 = 1.0 / 60.0;

const MANIFEST: &str = r#"[package]
id = "patina-perms"
name = "patina-perms"
display_name = "Patina permissions"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_perms.component.wasm"
data_format = 1

[runtime]
memory = "scratch"

[[permissions.declare]]
name = "patina-perms.open"
default = "player"

[[permissions.declare]]
name = "patina-perms.start"
default = "admin"

[[limits]]
name = "patina-perms.towers.max"
default = { player = 3, admin = 10 }
max = 100
"#;

const SCRIPT: &str = r#"// On the realm's carrier: what each player may do, each second.
component Gate {
    sync var runs = 0
    sync var opens = 0
    sync var starts = 0
    sync var admins = 0
    sync var towers = 0

    on every 1s {
        runs += 1
        for p in world.players {
            opens = 0
            if p.may("patina-perms.open") { opens = 1 }
            starts = 0
            if p.may("patina-perms.start") { starts = 1 }
            admins = 0
            if p.is_admin { admins = 1 }
            towers = p.limit("patina-perms.towers.max") ?? -1
        }
    }
}

// On the body, on the player's own machine: the same of `me`.
client component Sight {
    var open = 0
    var start = 0
    var admin = 0
    var towers = 0
    var noticed = 0

    on frame {
        if entity == me {
            // A3: a notice on this machine's screen, once.
            if noticed == 0 {
                me.notify("Permissions read", level: .warn)
                noticed = 1
            }
            open = 0
            if me.may("patina-perms.open") { open = 1 }
            start = 0
            if me.may("patina-perms.start") { start = 1 }
            admin = 0
            if me.is_admin { admin = 1 }
            towers = me.limit("patina-perms.towers.max") ?? -1
        }
    }
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-perms:realm",
    scope: Realm("manifold:default"),
    components: ["patina-perms:gate"],
)
"#;

const PARTS: &[&str] = &["patina-perms:sight"];

fn run(server: &mut Server, viewer: &mut Viewer, n: u32) {
    for _ in 0..n {
        server.step_with_viewers(&mut [], &mut [viewer], 1).unwrap();
        viewer.frame(DT);
    }
}

/// The gate's runs, then what the server says of the player: open, start, admin,
/// towers.
fn gate(server: &mut Server) -> Vec<i64> {
    let carrier = support::realm_carrier(server);
    support::ints(&support::part(server, carrier, "patina-perms:gate--public"))
}

/// What client code says of `me`: open, start, admin, towers; then whether it put
/// up its notice and went on past it.
fn sight(viewer: &Viewer) -> Vec<i64> {
    let me = viewer.local_player().expect("the viewer's body");
    let all = support::ints(
        &viewer
            .component(me.entity, "patina-perms:sight--client")
            .expect("the sight on this machine"),
    );
    assert_eq!(all[4], 1, "the notice was put up and the frame went on: {all:?}");
    all[..4].to_vec()
}

#[test]
fn a_player_may_or_may_not_and_an_admin_may() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/perms.pta", SCRIPT);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, PARTS, true);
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
    let mut viewer = server
        .join_viewer("Bo", ViewerOptions { player_model: None })
        .expect("a player joins");
    run(&mut server, &mut viewer, 150);
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let peer = viewer.player_id().expect("joined");
    // What the engine's own table says of the player: open, start, admin, towers.
    let table = |server: &mut Server| {
        server
            .with_world(move |world| {
                let t = world.resource::<ConnectionPermission>();
                vec![
                    i64::from(t.has_node(peer, "patina-perms.open")),
                    i64::from(t.has_node(peer, "patina-perms.start")),
                    i64::from(t.get(peer) == Some(PermissionLevel::Admin)),
                    t.limit(peer, "patina-perms.towers.max").unwrap_or(-1),
                ]
            })
            .unwrap()
    };

    // As it joined (a local host joins as an admin, with each limit's ceiling).
    let joined = table(&mut server);
    eprintln!("A2: as it joined, the engine says {joined:?}");
    let g = gate(&mut server);
    assert!(g[0] >= 2, "the gate ran: {g:?}");
    assert_eq!(&g[1..], &joined[..], "the server's answers: {g:?}");
    assert_eq!(sight(&viewer), joined, "client code's answers of `me`");

    // Set to a player: the open node and the player's limit; the start node is
    // admins'.
    let changed = server
        .with_world(move |world| {
            world
                .resource_mut::<ConnectionPermission>()
                .set_level(peer, PermissionLevel::Player)
        })
        .unwrap();
    assert!(changed, "the player's level was set");
    run(&mut server, &mut viewer, 150);
    let now = table(&mut server);
    eprintln!("A2: as a player, the engine says {now:?}");
    assert_ne!(now, joined, "the level changed what the player holds");
    let g = gate(&mut server);
    assert_eq!(&g[1..], &now[..], "the server's answers: {g:?}");
    assert_eq!(sight(&viewer), now, "client code's answers of `me`");
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    server.shutdown().unwrap();
}
