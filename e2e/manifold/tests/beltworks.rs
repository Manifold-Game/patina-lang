//! Rung 11 end to end: a block that offers a trait across mods, through the
//! conveyor of `examples/scripts/09-freeze-spell`.
//!
//! Three mods: the trait `Freezable` in the base library (here
//! `tests/mods/base-standins`); the caster `tests/mods/patina-nova`, with its own
//! offerer (`puddle.pta`) left out, so that its search in a region goes by
//! `entity.offering-near` and finds block cells too; and
//! `tests/mods/patina-beltworks`, whose conveyor is a block, the example's script as
//! written. The caster has never heard of Beltworks: its call reaches the block's
//! code through the engine's `calls.call-on`, by the handle the search gave, and
//! runs with the cell as `block`.
//!
//! - `the_nova_freezes_a_conveyor_block`: a press freezes the conveyor in range
//!   (its cell's `frozen`) and not one out of range; after the duration the
//!   conveyor's own task, owned by its cell, thaws it, and the conveyor hears
//!   its `thawed` once (the test mod's `on thawed` counts in its cell's `thaws`).
//! - `a_broken_conveyor_drops_its_thaw`: broken while frozen, the cell's task is
//!   cancelled: nothing runs on the empty cell, and nothing is said.
//! - `a_frozen_conveyor_survives_a_restart`: the waiting thaw is saved with the
//!   chunk, and thaws the conveyor after a restart.
//! - `a_mod_without_build_state_fails_its_run_at_the_line`: setting a block's
//!   property needs `build.state`; without it the engine refuses the edit at the
//!   call, and the run fails there, in words, at the line, with no alarm.

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use manifold_world::{BlockPos, BlockRegistry, WorldSpaceId};
use support::{Session, copy_sources, player_pack, repo};

const NOVA_MOD: &str = "patina-nova";
const BELT_MOD: &str = "patina-beltworks";
const PACK: &str = "patina-e2e-blocks";
const NOVA: &str = "patina-nova:nova";
const CONVEYOR: &str = "beltworks:conveyor";
/// The conveyor mod's id.
const BELTWORKS: &str = "beltworks";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

struct Rig {
    #[allow(dead_code)]
    nova: Session,
    #[allow(dead_code)]
    belt: Session,
    server: Server,
    presser: Presser,
    /// Where the caster stands.
    at: glam::Vec3,
    /// The built mods' folders: the caster's and the conveyor's.
    dirs: (PathBuf, PathBuf),
    tmp: tempfile::TempDir,
}

/// The session. Without `build_state`, the conveyor mod's copy lists no
/// `build.state` in its `uses`.
fn rig(build_state: bool) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let standins = repo().join("tests/mods/base-standins");
    let nova_dir = tmp.path().join(NOVA_MOD);
    copy_sources(NOVA_MOD, &nova_dir);
    // The caster offers nothing itself: its search finds blocks too.
    std::fs::remove_file(nova_dir.join("scripts/puddle.pta")).unwrap();
    let mut nova = Session::open(&nova_dir, std::slice::from_ref(&standins));
    nova.build()
        .unwrap_or_else(|e| panic!("the nova compiles: {e:#?}"));
    let belt_dir = tmp.path().join(BELT_MOD);
    copy_sources(BELT_MOD, &belt_dir);
    if !build_state {
        let manifest = belt_dir.join("mod.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        let without = text.replace("uses = [\"build.state\"]", "uses = []");
        assert_ne!(text, without, "the conveyor mod lists `build.state`");
        std::fs::write(&manifest, without).unwrap();
    }
    let mut belt = Session::open(&belt_dir, std::slice::from_ref(&standins));
    let built = belt
        .build()
        .unwrap_or_else(|e| panic!("the conveyor compiles: {e:#?}"));
    eprintln!(
        "a full build of beltworks took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );

    player_pack(
        &tmp.path().join(PACK),
        PACK,
        &[
            "patina-nova:frost_nova",
            "patina-nova:frost_nova--settings",
            "patina-nova:cooldown",
            "patina-nova:cooldown--settings",
            "patina-nova:census",
            "patina-nova:census--public",
            "patina-nova:census--settings",
            "patina-nova:bare",
        ],
        true,
    );
    let (server, presser, at) = serve(tmp.path(), &nova_dir, &belt_dir);
    Rig {
        nova,
        belt,
        server,
        presser,
        at,
        dirs: (nova_dir, belt_dir),
        tmp,
    }
}

/// Serve the built mods, the world saved under `tmp`, and join the caster: the
/// server, the caster, and where they stand.
fn serve(tmp: &Path, nova_dir: &Path, belt_dir: &Path) -> (Server, Presser, glam::Vec3) {
    let booted = ModTest::at(nova_dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(belt_dir)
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
    let mut presser = server
        .join_presser(
            "Caster",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: false,
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    support::watch(&mut server, &mut presser, &mut []);
    presser.take_cues();
    let body = support::body_of(&mut server, player).expect("the caster's body");
    let at = support::position(&mut server, body);
    (server, presser, at)
}

impl Rig {
    /// Save the world, stop the server and start it again on the save.
    fn restart(self) -> Rig {
        let Rig {
            nova,
            belt,
            server,
            presser,
            dirs,
            tmp,
            ..
        } = self;
        drop(presser);
        server.shutdown().unwrap();
        let (server, presser, at) = serve(tmp.path(), &dirs.0, &dirs.1);
        Rig {
            nova,
            belt,
            server,
            presser,
            at,
            dirs,
            tmp,
        }
    }

    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], ticks)
            .unwrap();
    }

    /// Press `key` and let go; step until the server has answered the press and
    /// its handler, a tick later, has run.
    fn press(&mut self, key: &str) {
        self.presser.press(key).unwrap();
        self.presser.idle();
        support::until_answered(&mut self.server, &mut self.presser, &mut []);
        self.step(4);
    }

    /// The cell `dx` blocks along x from the caster's feet.
    fn cell(&self, dx: i32) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + dx,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32,
        ]
    }

    /// Place a conveyor at `pos`.
    fn put(&mut self, pos: [i32; 3]) {
        self.server.set_block(pos, CONVEYOR).unwrap();
        self.step(2);
        assert_eq!(
            self.server.block_at(pos).unwrap().as_deref(),
            Some(CONVEYOR),
            "a conveyor at {pos:?}"
        );
    }

    /// The conveyor at `pos`'s `frozen`, as the engine says it.
    fn frozen(&mut self, pos: [i32; 3]) -> Option<String> {
        self.prop(pos, "frozen")
    }

    /// Property `name` of the cell at `pos`, as the engine says it.
    fn prop(&mut self, pos: [i32; 3], name: &'static str) -> Option<String> {
        self.server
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

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
        support::quiet(&mut self.presser);
    }
}

#[test]
fn the_nova_freezes_a_conveyor_block() {
    let mut r = rig(true);
    // A conveyor 2 blocks from the caster, and one out of range (the radius is
    // 6 m).
    let (near, far) = (r.cell(2), r.cell(9));
    r.put(near);
    r.put(far);
    assert_eq!(r.frozen(near).as_deref(), Some("false"));

    // The press is the server's; its search finds the cell, and the call runs the
    // block's `freeze` with the cell as `block`.
    r.press(NOVA);
    assert_eq!(
        r.frozen(near).as_deref(),
        Some("true"),
        "another mod's conveyor, a block"
    );
    assert_eq!(r.frozen(far).as_deref(), Some("false"), "out of range");
    r.no_problems();

    // The duration is 5 s: the conveyor's own task, owned by its cell, thaws it.
    let rate = support::tick_rate(&mut r.server);
    r.step(5 * rate + 10);
    assert_eq!(r.frozen(near).as_deref(), Some("false"), "thawed");
    // And its `thawed`, raised on the cell, is heard by the conveyor, once.
    r.step(rate);
    assert_eq!(r.prop(near, "thaws").as_deref(), Some("1"), "heard once");
    assert_eq!(r.prop(far, "thaws").as_deref(), Some("0"), "never frozen");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_broken_conveyor_drops_its_thaw() {
    let mut r = rig(true);
    let near = r.cell(2);
    r.put(near);
    r.press(NOVA);
    assert_eq!(r.frozen(near).as_deref(), Some("true"), "frozen");
    // Broken while frozen: the cell is no conveyor, so its task is cancelled.
    r.server
        .set_block(near, manifold_world::block::AIR_NAME)
        .unwrap();
    r.step(2);
    let rate = support::tick_rate(&mut r.server);
    r.step(6 * rate);
    assert!(
        r.server
            .block_at(near)
            .unwrap()
            .is_none_or(|b| b != CONVEYOR),
        "nothing ran on the empty cell: {:?}",
        r.server.block_at(near).unwrap()
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_frozen_conveyor_survives_a_restart() {
    let mut r = rig(true);
    let near = r.cell(2);
    r.put(near);
    r.press(NOVA);
    assert_eq!(r.frozen(near).as_deref(), Some("true"), "frozen");
    r.no_problems();

    // Restarted with the thaw still waiting: it is saved with the chunk.
    let mut r = r.restart();
    assert_eq!(r.frozen(near).as_deref(), Some("true"), "still frozen");
    let rate = support::tick_rate(&mut r.server);
    r.step(6 * rate);
    assert_eq!(r.frozen(near).as_deref(), Some("false"), "thawed after it");
    r.step(rate);
    assert_eq!(r.prop(near, "thaws").as_deref(), Some("1"), "heard once");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_mod_without_build_state_fails_its_run_at_the_line() {
    let mut r = rig(false);
    let near = r.cell(2);
    r.put(near);
    r.press(NOVA);
    // Refused at the call: nothing of the run applies.
    assert_eq!(r.frozen(near).as_deref(), Some("false"), "nothing applied");
    let problems = support::problems(&mut r.server);
    for p in &problems {
        eprintln!("{}", p.notice());
    }
    // A refusal at the apply would be the engine's defect, said as an alarm.
    assert!(
        !problems.iter().any(|p| p.reason.contains("edits alarm")),
        "no alarm: {problems:#?}"
    );
    let theirs: Vec<_> = problems.iter().filter(|p| p.module == BELTWORKS).collect();
    assert_eq!(
        theirs.len(),
        1,
        "one problem of the conveyor mod's: {problems:#?}"
    );
    assert!(
        theirs[0]
            .reason
            .contains("the block's `frozen` was not set")
            && theirs[0].reason.contains("build.state"),
        "{}",
        theirs[0].reason
    );
    let script =
        std::fs::read_to_string(repo().join("tests/mods/patina-beltworks/scripts/conveyor.pta"))
            .unwrap();
    let at = theirs[0].primary_position().expect("a source position");
    assert_eq!(
        (at.path.as_str(), at.line),
        (
            "scripts/conveyor.pta",
            support::line_of(&script, "block.frozen = true")
        )
    );
    r.server.shutdown().unwrap();
}
