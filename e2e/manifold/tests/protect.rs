//! TIER-2 A7 end to end, in a headless Manifold server: an area protected
//! (`world.protect(area, unless: "node", reason:)`) and unprotected
//! (`world.unprotect(area)`), seen through the engine's own check of whether a
//! player may edit a cell (`world.can_edit(at, by: player)`, `world-edit.may-edit`).
//! One mod, written here, declaring the node (admins hold it); the test makes the
//! joining player a player. The area is a sphere, so the glue's boxes are its cells:
//! a cell of its bounds outside it stays editable.
//!
//! Then a restart: a protection is saved with the world and back after it, and one
//! set `until_restart: true` is not.

mod support;

use manifold_engine::PermissionLevel;
use manifold_mod_test::{ModTest, ServeOptions};
use manifold_server_state::connection_permission::ConnectionPermission;
use support::{Session, player_pack, write};

const MOD: &str = "patina-prot";
const PACK: &str = "patina-e2e-prot";
const GUARD_PUBLIC: &str = "patina-prot:guard--public";

const MANIFEST: &str = r#"[package]
id = "patina-prot"
name = "patina-prot"
display_name = "Patina protections"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_prot.component.wasm"
data_format = 1

[runtime]
memory = "scratch"

# `world.can_edit(at, by: p)` asks as the player, lent the mod's nodes: a player
# here holds no `build.edit` of their own.
[permissions]
uses = ["build.act-as-player", "build.edit"]

[[permissions.declare]]
name = "patina-prot.build"
default = "admin"
"#;

const SCRIPT: &str = r#"// On every player's body: a sphere above it protected, then let go.
component Guard {
    sync var runs = 0
    sync var before = 0
    sync var inside = 0
    sync var rim = 0
    sync var corner = 0
    sync var far = 0
    sync var after = 0
    var ox = 0
    var oy = 0
    var oz = 0

    fn zone() -> Area {
        return Area.sphere(BlockPos(x: ox, y: oy + 6, z: oz), radius: 2)
    }

    fn may(at: BlockPos) -> int {
        var yes = 1
        for p in world.players {
            if !world.can_edit(at, by: p) { yes = 0 }
        }
        return yes
    }

    on every 1s {
        // Counted from when the test has made every player a plain player, who
        // lacks the node.
        for p in world.players { if p.may("patina-prot.build") { return } }
        if world.players.count == 0 { return }
        runs += 1
        let centre = BlockPos(x: ox, y: oy + 6, z: oz)
        if runs == 1 {
            let here = entity.position.block
            ox = here.x
            oy = here.y
            oz = here.z
            before = may(BlockPos(x: ox, y: oy + 6, z: oz))
            world.protect(zone(), unless: "patina-prot.build", reason: "Kept for the test")
        }
        if runs == 3 {
            inside = may(centre)
            rim = may(BlockPos(x: ox + 2, y: oy + 6, z: oz))
            corner = may(BlockPos(x: ox + 2, y: oy + 8, z: oz + 2))
            far = may(BlockPos(x: ox + 9, y: oy + 6, z: oz))
            // Protected again: the same area, replaced, not added.
            world.protect(zone(), unless: "patina-prot.build", reason: "Still kept")
        }
        if runs == 5 { world.unprotect(zone()) }
        if runs == 7 { after = may(centre) }
    }
}
"#;

const PARTS: &[&str] = &["patina-prot:guard", "patina-prot:guard--public"];

#[test]
fn an_area_is_protected_from_players_without_the_node_and_let_go() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/guard.pta", SCRIPT);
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
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada.player_id().is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let player = ada.player_id().expect("joined");
    // A local host joins as an admin, who holds every node at any level: make ada
    // a plain player, neither, who may build (`build.edit`, as a server grants it).
    let changed = server
        .with_world(move |world| {
            let mut table = world.resource_mut::<ConnectionPermission>();
            let Some(mut grant) = table.grant_of(player).cloned() else {
                return false;
            };
            grant.level = PermissionLevel::Player;
            grant.local_host = false;
            grant.grant.push("build.edit".into());
            table.insert_connection(player, grant);
            !table.has_node(player, "patina-prot.build")
        })
        .unwrap();
    assert!(changed, "ada is a plain player, without the node");
    let body = support::body_of(&mut server, player).expect("ada's body");
    server.step_with(&mut [&mut ada], 60 * 9).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let got = support::ints(&support::part(&mut server, body, GUARD_PUBLIC));
    let seen = format!("guard {got:?}");
    eprintln!("A7: {seen}");
    let [runs, before, inside, rim, corner, far, after, ..] = got[..] else {
        panic!("seven values: {seen}");
    };
    assert!(runs >= 7, "{seen}");
    assert_eq!(before, 1, "editable before: {seen}");
    assert_eq!(inside, 0, "the centre protected: {seen}");
    assert_eq!(rim, 0, "a cell on the sphere's rim protected: {seen}");
    assert_eq!(corner, 1, "a corner of its bounds, outside the sphere, not: {seen}");
    assert_eq!(far, 1, "nor a cell away from it: {seen}");
    assert_eq!(after, 1, "editable once let go: {seen}");
    server.shutdown().unwrap();
}

/// Protects twice on its first second: a box kept across restarts, and a sphere for
/// this run only.
const SAVING: &str = r#"component Guard {
    sync var runs = 0
    on every 1s {
        runs += 1
        if runs != 1 { return }
        let here = entity.position.block
        world.protect(Area.box(here.above, to: here.above.above), unless: "patina-prot.build", reason: "Kept across restarts")
        world.protect(Area.sphere(here.above, radius: 3), unless: "patina-prot.build", reason: "Only this run", until_restart: true)
    }
}
"#;

/// Protects nothing: what is protected after the restart came from the save.
const IDLE: &str = r#"component Guard {
    sync var runs = 0
}
"#;

/// Serve the mod built under `tmp`, its world saved under it too, and join a
/// player.
fn serve(tmp: &std::path::Path) -> (manifold_mod_test::Server, manifold_mod_test::Client) {
    let booted = ModTest::at(tmp.join(MOD))
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada.player_id().is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step_with(&mut [&mut ada], 60 * 3).unwrap();
    (server, ada)
}

/// The mod's protections as the engine holds them: each one's reason (its words, or
/// its message's key) and whether it lasts only until the restart.
fn held(server: &mut manifold_mod_test::Server) -> Vec<(String, bool)> {
    use manifold_server_state::protections::Protections;
    server
        .with_world(|world| {
            world
                .resource::<Protections>()
                .of(MOD)
                .iter()
                .map(|p| {
                    let told = p.reason.as_plain().unwrap_or(&p.reason.key);
                    (told.to_string(), p.until_restart)
                })
                .collect()
        })
        .unwrap()
}

#[test]
fn a_protection_is_saved_unless_it_lasts_until_the_restart() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/guard.pta", SAVING);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, PARTS, true);

    let (mut server, ada) = serve(tmp.path());
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let got = held(&mut server);
    let seen = format!("{got:?}");
    let [(kept, false), (only, true)] = &got[..] else {
        panic!("a saved one, then one until the restart: {seen}");
    };
    assert!(support::is_text(kept, "Kept across restarts"), "{seen}");
    assert!(support::is_text(only, "Only this run"), "{seen}");
    drop(ada);
    server.shutdown().unwrap();

    // Started again with a script that protects nothing.
    write(&dir, "scripts/guard.pta", IDLE);
    session
        .build()
        .unwrap_or_else(|e| panic!("the idle mod compiles: {e:#?}"));
    let (mut server, _ada) = serve(tmp.path());
    let got = held(&mut server);
    let seen = format!("{got:?}");
    let [(kept, false)] = &got[..] else {
        panic!("the saved one back, the other gone: {seen}");
    };
    assert!(support::is_text(kept, "Kept across restarts"), "{seen}");
    server.shutdown().unwrap();
}
