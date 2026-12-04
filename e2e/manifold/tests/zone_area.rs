//! B6 end to end, in a headless Manifold server (the owner's decision of 2026-12-04:
//! an area comes from a zone's data file). A zone's archetype declares its trigger
//! volume (`"manifold-ai:trigger-volume": (size: (6, 4, 2))`); the zone's own
//! component reads `entity.area`, the cells the volume holds where it stands (the
//! engine's `entity.zone-of`), and protects them (`world.protect`). The engine's own
//! check of whether a player may edit a cell (`world.can_edit`) then refuses a cell
//! inside and allows the cell just past its far end.

mod support;

use manifold_engine::PermissionLevel;
use manifold_mod_test::{ModTest, ServeOptions};
use manifold_server_state::connection_permission::ConnectionPermission;
use support::{Session, player_pack, write};

const MOD: &str = "patina-zone";
const PACK: &str = "patina-e2e-zone";
const TRACK_PUBLIC: &str = "patina-zone:track--public";

const MANIFEST: &str = r#"[package]
id = "patina-zone"
name = "patina-zone"
display_name = "Patina zones"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_zone.component.wasm"
data_format = 1

[runtime]
memory = "scratch"

[permissions]
uses = ["build.act-as-player", "build.edit"]

[[permissions.declare]]
name = "patina-zone.build"
default = "admin"
"#;

/// The zone: a box of trigger volume, 6 across, 4 up, 2 deep.
const TRACK_ARCHETYPE: &str = r#"Archetype(id: "patina-zone:track", persistence: Session,
    components: {
        "manifold-sim:position": (),
        "manifold-ai:trigger-volume": (size: (6, 4, 2)),
        "patina-zone:track": (),
        "patina-zone:track--public": (),
    })
"#;

const SCRIPT: &str = r#"// On the zone: its area read, protected, then checked.
component Track {
    sync var runs = 0
    sync var cells = 0
    sync var lo_x = 0
    sync var lo_y = 0
    sync var lo_z = 0
    sync var hi_x = 0
    sync var hi_y = 0
    sync var hi_z = 0
    sync var inside = 0
    sync var past = 0

    fn may(at: BlockPos) -> int {
        var yes = 1
        for p in world.players {
            if !world.can_edit(at, by: p) { yes = 0 }
        }
        return yes
    }

    on every 1s {
        // Counted from when the test has made every player a plain player.
        for p in world.players { if p.may("patina-zone.build") { return } }
        if world.players.count == 0 { return }
        let area = entity.area ?? return
        runs += 1
        if runs == 1 {
            cells = area.cells.count
            match area.bounds {
                .box(from, to) => {
                    lo_x = from.x
                    lo_y = from.y
                    lo_z = from.z
                    hi_x = to.x
                    hi_y = to.y
                    hi_z = to.z
                }
                else => {}
            }
            world.protect(area, unless: "patina-zone.build", reason: "The track")
        }
        if runs == 3 {
            inside = may(BlockPos(x: hi_x, y: lo_y, z: lo_z))
            past = may(BlockPos(x: hi_x + 1, y: lo_y, z: lo_z))
        }
    }
}
"#;

#[test]
fn a_zones_area_from_its_data_file_is_protected() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/track.pta", SCRIPT);
    write(&dir, "data/archetypes/track.ron", TRACK_ARCHETYPE);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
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
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada.player_id().is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let player = ada.player_id().expect("joined");
    // A local host joins as an admin: make ada a plain player who may build.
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
            !table.has_node(player, "patina-zone.build")
        })
        .unwrap();
    assert!(changed, "ada is a plain player, without the node");
    // The zone, placed on a cell's corner ten blocks from ada.
    let body = support::body_of(&mut server, player).expect("ada's body");
    let at = support::position(&mut server, body).floor() + glam::Vec3::new(10.0, 0.0, 0.0);
    let track = support::spawn(&mut server, "patina-zone:track", at);
    server.step_with(&mut [&mut ada], 60 * 5).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let got = support::ints(&support::part(&mut server, track, TRACK_PUBLIC));
    let seen = format!("track {got:?} at {at}");
    eprintln!("B6: {seen}");
    let [
        runs,
        cells,
        lo_x,
        lo_y,
        lo_z,
        hi_x,
        hi_y,
        hi_z,
        inside,
        past,
    ] = got[..]
    else {
        panic!("ten values: {seen}");
    };
    assert!(runs >= 3, "{seen}");
    // 6 × 4 × 2 cells: three either side of it across, four up from its floor, one
    // either side of it deep.
    assert_eq!(cells, 48, "{seen}");
    let (x, y, z) = (at.x as i64, at.y as i64, at.z as i64);
    assert_eq!(
        (lo_x, lo_y, lo_z, hi_x, hi_y, hi_z),
        (x - 3, y, z - 1, x + 2, y + 3, z),
        "{seen}"
    );
    assert_eq!(inside, 0, "a cell of the zone is protected: {seen}");
    assert_eq!(past, 1, "the cell past its end is not: {seen}");
    server.shutdown().unwrap();
}
