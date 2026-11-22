//! A block type's trait function that `fails`, called from another mod (patina-1.0
//! 278; trait-remainders, P0439 retired): the block's cell export answers `failed`
//! with the error's value, as a component's offered function does, and the caller
//! handles it as any failing trait call.
//!
//! Two mods, built from rung 11's (`beltworks.rs`): `tests/mods/patina-beltworks`,
//! whose conveyor block also offers `Stocked` here, a trait of its own whose `take`
//! fails while the conveyor is frozen; and `tests/mods/patina-nova`, which depends on
//! Beltworks here, its census calling `take` on every `Stocked` thing near the caster
//! and counting what it got and what failed. Its nova freezes the conveyor between
//! two censuses.

mod support;

use std::path::Path;
use std::sync::Arc;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use manifold_world::{BlockPos, BlockRegistry, WorldSpaceId};
use support::{Session, copy_sources, ints, player_pack};

const NOVA_MOD: &str = "patina-nova";
const BELT_MOD: &str = "patina-beltworks";
const PACK: &str = "patina-e2e-blocks";
const NOVA: &str = "patina-nova:nova";
const CENSUS: &str = "patina-nova:census";
const CENSUS_PUBLIC: &str = "patina-nova:census--public";
const CONVEYOR: &str = "beltworks:conveyor";
const LATENCY: u32 = 6;

const STOCKED: &str = "pub enum Short { frozen }

pub trait Stocked {
    fn take(n: int) -> int fails Short acts
}
";

const TAKE: &str = "
    fn take(n: int) -> int fails Short acts {
        block.thaws = 3
        if block.frozen {
            fail .frozen
        }
        block.thaws = 0
        return n
    }
}
";

const CENSUS_SCRIPT: &str = "// Test-only: calls `take` on every `Stocked` thing near the body.

component Census {
    let radius = 6m
    sync var seen = 0
    sync var took = 0
    sync var refused = 0

    on press(@patina-nova:census) {
        seen = 0
        took = 0
        refused = 0
        for thing in world.all(Stocked, within: radius, of: entity.position) {
            seen += 1
            match thing.take(2) {
                n: int => { took += n }
                .frozen => { refused += 1 }
                else => {}
            }
        }
    }
}
";

/// Beltworks with `Stocked` on its conveyor, and the nova depending on it with the
/// census above.
fn sources(tmp: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let belt = tmp.join(BELT_MOD);
    copy_sources(BELT_MOD, &belt);
    std::fs::write(belt.join("scripts/stocked.pta"), STOCKED).unwrap();
    let conveyor = belt.join("scripts/conveyor.pta");
    let text = std::fs::read_to_string(&conveyor).unwrap();
    let offered = text.replace(
        "block Conveyor: Freezable {",
        "block Conveyor: Freezable, Stocked {",
    );
    assert_ne!(text, offered, "the conveyor offers Freezable");
    // The conveyor's block ends the file: `take` goes in before its last brace.
    let end = offered.trim_end().rfind('}').unwrap();
    std::fs::write(&conveyor, format!("{}{TAKE}", &offered[..end])).unwrap();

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

fn prop(server: &mut Server, pos: [i32; 3], name: &'static str) -> Option<String> {
    server
        .with_world(move |world| {
            let registry = {
                let resources = world.resources_ref();
                Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
            };
            let value = manifold_server_state::script_edit::block_at(
                world,
                WorldSpaceId::DEFAULT,
                BlockPos::new(pos[0], pos[1], pos[2]),
            )?;
            registry.prop_text(value, name)
        })
        .unwrap()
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
fn a_block_types_trait_function_that_fails_crosses_its_failure() {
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

    // Not frozen: `take(2)` gives 2, its writes kept (thaws back to 0).
    press(&mut server, &mut presser, CENSUS);
    let census = ints(&support::part(&mut server, body, CENSUS_PUBLIC));
    let problems = support::notices(&mut server);
    assert_eq!(census, [1, 2, 0], "seen, took, refused; {problems:#?}");
    assert_eq!(prop(&mut server, near, "thaws").as_deref(), Some("0"));

    // Frozen by the nova: `take` fails with `.frozen`, the census counts the
    // failure, and the call's write (thaws = 3) is undone with it.
    press(&mut server, &mut presser, NOVA);
    assert_eq!(prop(&mut server, near, "frozen").as_deref(), Some("true"));
    press(&mut server, &mut presser, CENSUS);
    let census = ints(&support::part(&mut server, body, CENSUS_PUBLIC));
    let thaws = prop(&mut server, near, "thaws");
    let problems = support::notices(&mut server);
    let seen = format!("census {census:?}, thaws {thaws:?}, problems {problems:#?}");
    assert_eq!(
        census,
        [1, 0, 1],
        "the failure crossed as `.frozen`; {seen}"
    );
    assert_eq!(
        thaws.as_deref(),
        Some("0"),
        "the failed call undone; {seen}"
    );
    assert!(
        problems.is_empty(),
        "a handled failure is no problem: {seen}"
    );
    support::quiet(&mut presser);
    server.shutdown().unwrap();
}
