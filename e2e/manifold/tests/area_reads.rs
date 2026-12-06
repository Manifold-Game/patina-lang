//! TIER-2 A1 end to end, in a headless Manifold server: what an area holds of a type
//! of block (`world.count`, `world.find`), the block a place is in (`place.block`)
//! and a block's centre (`pos.centre`). One mod, written here: a component on every
//! player's body that, each second, reads the box around the body's cell.
//!
//! The test puts two of the mod's pads near the body; the component's third run
//! puts one more itself and counts again in the same run, so the count reads its
//! own run's edit (through the tick's drafts).

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, player_pack, write};

const MOD: &str = "patina-areads";
const PACK: &str = "patina-e2e-areads";
const PAD: &str = "patina-areads:pad";
const SURVEY_PUBLIC: &str = "patina-areads:survey--public";

const MANIFEST: &str = r#"[package]
id = "patina-areads"
name = "patina-areads"
display_name = "Patina area reads"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_areads.component.wasm"
data_format = 1

[assets]
dir = "assets"

[runtime]
memory = "scratch"
"#;

const PAD_BLOCK: &str = r#"Block(name: "patina-areads:pad", is_solid: true, render_pass: Opaque,
    textures: All("patina-areads:block/pad"))
"#;

const SCRIPT: &str = r#"// On every player's body: the box from 4 blocks either side of the body's cell, and
// from its feet to 2 above.
component Survey {
    sync var runs = 0
    sync var pads = 0
    sync var one = 0
    sync var dx = 0
    sync var dy = 0
    sync var dz = 0
    sync var all = 0
    sync var drafted = 0
    sync var round = 0
    sync var west = 0
    sync var hx = 0
    sync var hy = 0
    sync var hz = 0

    on every 1s {
        // The cell the feet are in: on the floor, the one above its top.
        let here = entity.position.block
        let area = Area.box(BlockPos(x: here.x + 4, y: here.y + 2, z: here.z + 4), to: BlockPos(x: here.x - 4, y: here.y, z: here.z - 4))
        pads = world.count(@patina-areads:pad, in: area)
        let first = world.find(@patina-areads:pad, in: area, at_most: 1)
        one = first.count
        for c in first {
            dx = c.x - here.x
            dy = c.y - here.y
            dz = c.z - here.z
        }
        all = world.find(@patina-areads:pad, in: area, at_most: 100).count
        if runs == 2 {
            world.set_block(BlockPos(x: here.x - 2, y: here.y + 2, z: here.z - 2), to: @patina-areads:pad) ?? return
            drafted = world.count(@patina-areads:pad, in: area) - pads
        }
        if here.centre.block == here { round = 1 }
        west = (0.5m * .west).block.x
        hx = here.x
        hy = here.y
        hz = here.z
        runs += 1
    }
}
"#;

const PARTS: &[&str] = &["patina-areads:survey", "patina-areads:survey--public"];

#[test]
fn an_area_is_counted_and_searched_for_a_type_of_block() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/survey.pta", SCRIPT);
    write(&dir, "assets/blocks/pad.ron", PAD_BLOCK);
    write(&dir, "data/declarations/blocks.ron", "[\"blocks/pad.ron\"]\n");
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
    server.step_with(&mut [&mut ada], 30).unwrap();
    let player = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("ada's body");
    // The body's cell, as the component reads it.
    server.step_with(&mut [&mut ada], 60 * 2).unwrap();
    let survey = |server: &mut manifold_mod_test::Server| {
        support::ints(&support::part(server, body, SURVEY_PUBLIC))
    };
    let first = survey(&mut server);
    let here = [first[10] as i32, first[11] as i32, first[12] as i32];
    // Two pads: one level with the feet, one a block up and further on; neither
    // where the component puts its own.
    for d in [[3, 0, 1], [-1, 1, 4]] {
        let cell = [here[0] + d[0], here[1] + d[1], here[2] + d[2]];
        server.set_block(cell, PAD).unwrap();
    }
    server.step_with(&mut [&mut ada], 60 * 5).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let survey = survey(&mut server);
    let seen = format!("survey {survey:?} at {here:?}");
    let [runs, pads, one, dx, dy, dz, all, drafted, round, west, ..] = survey[..] else {
        panic!("thirteen values: {seen}");
    };
    assert_eq!(&survey[10..], &first[10..], "the body stayed in its cell: {seen}");
    assert!(runs >= 4, "{seen}");
    assert_eq!(pads, 3, "the test's two and the component's own: {seen}");
    assert_eq!(all, 3, "found as counted: {seen}");
    assert_eq!(one, 1, "at most one: {seen}");
    assert_eq!(
        (dx, dy, dz),
        (3, 0, 1),
        "the first in the order `cells` lists: {seen}"
    );
    assert_eq!(drafted, 1, "the run's own edit, read in the run: {seen}");
    assert_eq!(round, 1, "a cell's centre is in the cell: {seen}");
    assert_eq!(west, -1, "half a block west of 0 is in the cell at -1: {seen}");
    server.shutdown().unwrap();
}
