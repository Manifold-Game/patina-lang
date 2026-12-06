//! TIER-2 A6 end to end, in a headless Manifold server: a sphere filled so it can be
//! undone (`wait world.fill(area, with:, undo: true)`), one kind of block replaced
//! by another in a column (`wait world.replace`), and edits reverted (`wait
//! edit.revert()`): one cleanly, one after another edit changed its cells, which
//! the engine refuses as a conflict. One mod, written here: a component on every
//! player's body that does one step every other second and counts what each left,
//! over the shapes themselves (`world.count` on a sphere and a column).

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, player_pack, write};

const MOD: &str = "patina-aedits";
const PACK: &str = "patina-e2e-aedits";
const BUILDER_PUBLIC: &str = "patina-aedits:builder--public";

const MANIFEST: &str = r#"[package]
id = "patina-aedits"
name = "patina-aedits"
display_name = "Patina area edits"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_aedits.component.wasm"
data_format = 1

[assets]
dir = "assets"

[runtime]
memory = "scratch"
"#;

const PAD_BLOCK: &str = r#"Block(name: "patina-aedits:pad", is_solid: true, render_pass: Opaque,
    textures: All("patina-aedits:block/pad"))
"#;

const GLASS_BLOCK: &str = r#"Block(name: "patina-aedits:glass", is_solid: true, render_pass: Opaque,
    textures: All("patina-aedits:block/glass"))
"#;

const SCRIPT: &str = r#"// On every player's body: over the air above it, a sphere filled and undone, a
// column of it turned to glass, and a second sphere filled and undone.
component Builder {
    sync var runs = 0
    sync var filled = 0
    sync var in_a = 0
    sync var box_a = 0
    sync var swapped = 0
    sync var glass = 0
    sync var conflict = 0
    sync var filled_b = 0
    sync var back = 0
    sync var in_b = 0
    sync var refused = 0
    var ox = 0
    var oy = 0
    var oz = 0
    var a: Edit? = none
    var b: Edit? = none

    fn sphere_a() -> Area {
        return Area.sphere(BlockPos(x: ox, y: oy + 6, z: oz), radius: 2)
    }

    fn sphere_b() -> Area {
        return Area.sphere(BlockPos(x: ox + 8, y: oy + 6, z: oz), radius: 1)
    }

    fn column() -> Area {
        return Area.column(BlockPos(x: ox, y: oy + 4, z: oz), radius: 0, height: 5)
    }

    fn pave_a() {
        match wait world.fill(sphere_a(), with: @patina-aedits:pad, undo: true) {
            e: Edit => {
                filled = e.changed
                a = e
            }
            .refused(r) => { refused += 1 }
            .conflict => { refused += 1 }
        }
    }

    fn swap() {
        match wait world.replace(@patina-aedits:pad, with: @patina-aedits:glass, in: column()) {
            n: int => { swapped = n }
            .refused(r) => { refused += 10 }
            .conflict => { refused += 10 }
        }
    }

    fn undo_a() {
        if let e = a {
            match wait e.revert() {
                n: int => { refused += 100 }
                .refused(r) => { refused += 100 }
                .conflict => { conflict = 1 }
            }
        }
    }

    fn pave_b() {
        match wait world.fill(sphere_b(), with: @patina-aedits:pad, undo: true) {
            e: Edit => {
                filled_b = e.changed
                b = e
            }
            .refused(r) => { refused += 1000 }
            .conflict => { refused += 1000 }
        }
    }

    fn undo_b() {
        if let e = b {
            match wait e.revert() {
                n: int => { back = n }
                .refused(r) => { refused += 10000 }
                .conflict => { refused += 10000 }
            }
        }
    }

    on every 1s {
        runs += 1
        if runs == 1 {
            let here = entity.position.block
            ox = here.x
            oy = here.y
            oz = here.z
            start pave_a()
        }
        if runs == 3 { start swap() }
        if runs == 5 {
            start undo_a()
            start pave_b()
        }
        if runs == 7 { start undo_b() }
        in_a = world.count(@patina-aedits:pad, in: sphere_a())
        box_a = world.count(@patina-aedits:pad, in: sphere_a().bounds)
        glass = world.count(@patina-aedits:glass, in: column())
        in_b = world.count(@patina-aedits:pad, in: sphere_b())
    }
}
"#;

const PARTS: &[&str] = &["patina-aedits:builder", "patina-aedits:builder--public"];

#[test]
fn an_area_is_filled_replaced_and_undone() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/builder.pta", SCRIPT);
    write(&dir, "assets/blocks/pad.ron", PAD_BLOCK);
    write(&dir, "assets/blocks/glass.ron", GLASS_BLOCK);
    write(
        &dir,
        "data/declarations/blocks.ron",
        "[\"blocks/pad.ron\", \"blocks/glass.ron\"]\n",
    );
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
    let builder = |server: &mut manifold_mod_test::Server| {
        support::ints(&support::part(server, body, BUILDER_PUBLIC))
    };
    // Through the four steps, then two seconds more.
    server.step_with(&mut [&mut ada], 60 * 11).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let got = builder(&mut server);
    let seen = format!("builder {got:?}");
    eprintln!("A6: {seen}");
    let [
        runs,
        filled,
        in_a,
        box_a,
        swapped,
        glass,
        conflict,
        filled_b,
        back,
        in_b,
        refused,
        ..,
    ] = got[..]
    else {
        panic!("eleven values: {seen}");
    };
    assert!(runs >= 9, "{seen}");
    assert_eq!(refused, 0, "no step was refused: {seen}");
    assert_eq!(filled, 33, "a sphere of radius 2 holds 33 cells: {seen}");
    assert_eq!(swapped, 5, "the column's five cells, all in the sphere: {seen}");
    assert_eq!(glass, 5, "glass where the column was: {seen}");
    assert_eq!(
        conflict, 1,
        "the replace changed the sphere's cells, so undoing it conflicts: {seen}"
    );
    assert_eq!(in_a, 28, "the conflicted undo wrote nothing: {seen}");
    assert_eq!(box_a, 28, "and nothing outside the sphere was filled: {seen}");
    assert_eq!(filled_b, 7, "a sphere of radius 1 holds 7 cells: {seen}");
    assert_eq!(back, 7, "its undo changed them back: {seen}");
    assert_eq!(in_b, 0, "and left none of it: {seen}");
    server.shutdown().unwrap();
}
