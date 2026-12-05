//! A thing a query found asked the block it is (`thing.block`), that block asked
//! whether it is a dependency's block type (`?.Conveyor`) and where it is
//! (`.position`, its cell's centre), and the thing itself asked where it is
//! (`thing.position`: a block thing's cell centre, not the entity its found handle
//! would name) [X3, X5].
//!
//! Two mods, built from rung 11's (`beltworks.rs`): `tests/mods/patina-beltworks`
//! with its conveyor `pub block`, and `tests/mods/patina-nova`, which depends on
//! Beltworks here, its census asking each `Freezable` thing near the caster whether
//! it is a block, whether that block is a conveyor, and where the conveyor is.
//!
//! - `a_found_conveyor_is_asked_its_type_and_where_it_is`: a conveyor two blocks
//!   from the caster is found, is a block and a conveyor, and its centre is its
//!   cell's plus a half on each axis, asked of the block and of the thing.

mod support;

use std::path::Path;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack};

const NOVA_MOD: &str = "patina-nova";
const BELT_MOD: &str = "patina-beltworks";
const PACK: &str = "patina-e2e-blocks";
const CENSUS: &str = "patina-nova:census";
const CENSUS_PUBLIC: &str = "patina-nova:census--public";
const CONVEYOR: &str = "beltworks:conveyor";
const LATENCY: u32 = 6;

/// The census: what it found, how many were blocks and conveyors, the
/// conveyor's centre, and where the thing that is a block is, doubled to whole
/// numbers.
const CENSUS_SCRIPT: &str =
    "// Test-only: asks each `Freezable` thing near the body what block it is.

component Census {
    let radius = 6m
    sync var seen = 0
    sync var blocks = 0
    sync var belts = 0
    sync var x = 0
    sync var y = 0
    sync var z = 0
    sync var tx = 0
    sync var ty = 0
    sync var tz = 0

    on press(@patina-nova:census) {
        seen = 0
        blocks = 0
        belts = 0
        for thing in world.all(Freezable, within: radius, of: entity.position) {
            seen += 1
            if let cell = thing.block {
                blocks += 1
                tx = round(thing.position.x / 1m * 2)
                ty = round(thing.position.y / 1m * 2)
                tz = round(thing.position.z / 1m * 2)
            }
            if let belt = thing.block?.Conveyor {
                belts += 1
                x = round(belt.position.x / 1m * 2)
                y = round(belt.position.y / 1m * 2)
                z = round(belt.position.z / 1m * 2)
            }
        }
    }
}
";

/// Beltworks with its conveyor `pub`, and the nova depending on it with the census
/// above.
fn sources(tmp: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let belt = tmp.join(BELT_MOD);
    copy_sources(BELT_MOD, &belt);
    // Its conveyor `pub`: a dependent names only a dependency's `pub block` [X5].
    let conveyor = belt.join("scripts/conveyor.pta");
    let text = std::fs::read_to_string(&conveyor).unwrap();
    let public = text.replacen("\nblock Conveyor", "\npub block Conveyor", 1);
    assert_ne!(text, public, "beltworks' conveyor is a block");
    std::fs::write(&conveyor, public).unwrap();
    let nova = tmp.join(NOVA_MOD);
    copy_sources(NOVA_MOD, &nova);
    std::fs::remove_file(nova.join("scripts/puddle.pta")).unwrap();
    std::fs::write(nova.join("scripts/census.pta"), CENSUS_SCRIPT).unwrap();
    let manifest = nova.join("mod.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let with = text.replace("[deps]\n", "[deps]\nbeltworks = \"^0.1\"\n");
    assert_ne!(text, with, "the nova lists its dependencies");
    std::fs::write(&manifest, with).unwrap();
    (nova, belt)
}

fn press(server: &mut Server, presser: &mut Presser, key: &str) {
    presser.press(key).unwrap();
    presser.idle();
    support::until_answered(server, presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [presser], 4)
        .unwrap();
}

#[test]
fn a_found_conveyor_is_asked_its_type_and_where_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let deps = support::standins_and_base(&["base-logic"]);
    let (nova_dir, belt_dir) = sources(tmp.path());
    Session::open(&belt_dir, &deps)
        .build()
        .unwrap_or_else(|e| panic!("the conveyor compiles: {e:#?}"));
    let mut nova_deps = deps.clone();
    nova_deps.push(belt_dir.clone());
    Session::open(&nova_dir, &nova_deps)
        .build()
        .unwrap_or_else(|e| panic!("the nova compiles against beltworks: {e:#?}"));
    player_pack(
        &tmp.path().join(PACK),
        PACK,
        &[
            "patina-nova:frost_nova",
            "patina-nova:frost_nova--settings",
            "base:cooldown",
            "base:cooldown--settings",
            "patina-nova:census",
            "patina-nova:census--public",
            "patina-nova:census--settings",
            "patina-nova:bare",
        ],
        true,
    );

    let mut test = ModTest::at(&nova_dir);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test
        .with_dev_mod(&belt_dir)
        .with_dev_mod(tmp.path().join(PACK))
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
    let mut presser = server
        .join_presser(
            "Caster",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    support::watch(&mut server, &mut presser, &mut []);
    presser.take_cues();
    let body = support::body_of(&mut server, player).expect("the caster's body");
    let at = support::position(&mut server, body);
    let near = [
        at.x.floor() as i32 + 2,
        at.y.floor() as i32,
        at.z.floor() as i32,
    ];
    server.set_block(near, CONVEYOR).unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2)
        .unwrap();
    assert_eq!(server.block_at(near).unwrap().as_deref(), Some(CONVEYOR));

    press(&mut server, &mut presser, CENSUS);
    let census = ints(&support::part(&mut server, body, CENSUS_PUBLIC));
    let problems = support::notices(&mut server);
    let centre = near.map(|c| i64::from(c) * 2 + 1);
    assert_eq!(
        census,
        [
            1, 1, 1, centre[0], centre[1], centre[2], centre[0], centre[1], centre[2]
        ],
        "seen, blocks, conveyors, the conveyor's centre and the thing's position doubled; {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    support::quiet(&mut presser);
    server.shutdown().unwrap();
}
