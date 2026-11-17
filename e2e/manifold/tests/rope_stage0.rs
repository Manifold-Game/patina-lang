//! Rung 14, stage 0: the engine's client path for a `client component`, run end to
//! end before this compiler builds client code (`specs/rung-14.md`, section 0). It
//! prints its findings and asserts only what the spec rests on; nothing here is gated.
//!
//! The skeleton (`probe-mods/rope-skeleton`, a hand-written Rust mod, test-only) is
//! what a compiled `GrappleRope` will be: a replicated part on the body and two
//! `ClientFrame` systems that draw through `world-overlay.draw-frame`. The session
//! also runs the compiled grapple (`tests/mods/patina-grapple`). A client
//! orchestrator is loaded from the session's set as the native host loads its own
//! copy (`ModOrchestrator::load_client_set`), and the hosts' own frame driver
//! (`manifold_host_core::ClientFrameDriver`) runs it over the presser's world: the
//! body and its replicated parts as the presser's client applied them.
//!
//! Build the skeleton first, with the engine's own `cargo-mod`: `cargo mod build` in
//! `probe-mods/rope-skeleton`; for `a_reload_that_adds_a_frame_system`, also a build with
//! its `reloaded` feature on (one more frame system; `cargo mod build` takes no features, so
//! with `default = ["reloaded"]` for that build), saved beside it as
//! `patina_rope_skeleton.reloaded.component.wasm`.

mod support;

use std::path::{Path, PathBuf};
use std::time::Instant;

use manifold_client_state::overlay::FrameShapes;
use manifold_client_state::overlay::protocol::FrameShape;
use manifold_ecs::VoxelWorld;
use manifold_engine::dyn_resources::DynResources;
use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use manifold_wasm_host::WasmtimeOrchestratorLoad;
use serde::{Deserialize, Serialize};
use support::{Session, copy_sources, player_pack, repo};

const SKELETON: &str = "patina-rope-skeleton";
const COMPONENT: &str = "patina_rope_skeleton.component.wasm";
const HOOK: &str = "patina-rope-skeleton:hook";

/// The skeleton's `Seen`, field for field.
#[derive(Serialize, Deserialize, Default, Debug)]
#[allow(dead_code)]
struct Seen {
    frames: u64,
    hooks: u32,
    ropes: u32,
    dt_secs: f32,
    clock_frame: u64,
    socket_found: u32,
    socket_errors: u32,
    root: [f64; 3],
    draws_ok: u32,
    draw_error: String,
    marks_ok: u32,
    mark_error: String,
    spun: u64,
    grapples: u32,
    grapple_anchored: u32,
    grapple_anchor: [f64; 3],
}

fn tid(key: &str) -> u64 {
    manifold_mod_types::type_id_hash(key)
}

struct Rig {
    server: Server,
    presser: Presser,
    dirs: Vec<PathBuf>,
    _tmp: tempfile::TempDir,
}

/// The skeleton copied with a contract summary the engine's own reader writes.
fn skeleton(into: &Path) -> PathBuf {
    let from = repo().join("e2e/manifold/probe-mods/rope-skeleton");
    let to = into.join(SKELETON);
    std::fs::create_dir_all(&to).unwrap();
    for f in ["mod.toml", COMPONENT] {
        std::fs::copy(from.join(f), to.join(f)).unwrap_or_else(|e| {
            panic!(
                "{} is not built ({e}): run `cargo mod build` in {}",
                f,
                from.display()
            )
        });
    }
    let bytes = std::fs::read(to.join(COMPONENT)).unwrap();
    let summary =
        manifold_modloader::contract_summary::ContractSummary::from_component(&bytes).unwrap();
    std::fs::write(to.join("contract.toml"), summary.to_toml()).unwrap();
    to
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let skel = skeleton(tmp.path());
    let grapple = tmp.path().join("patina-grapple");
    copy_sources("patina-grapple", &grapple);
    let standins = repo().join("tests/mods/base-standins");
    let mut session = Session::open(&grapple, std::slice::from_ref(&standins));
    let text = session.file("grapple.pta");
    session
        .save("grapple.pta", &text)
        .expect("the grapple compiles");
    let players = tmp.path().join("patina-e2e-rope");
    player_pack(
        &players,
        "patina-e2e-rope",
        &[
            "patina-grapple:grapple",
            "patina-grapple:grapple--public",
            "patina-grapple:grapple--settings",
            "patina-grapple:cooldown",
            "patina-grapple:cooldown--settings",
            "patina-grapple:spotter",
            "patina-grapple:spotter--public",
            HOOK,
        ],
        true,
    );
    let booted = ModTest::at(&skel)
        .with_dev_mod(&grapple)
        .with_dev_mod(&standins)
        .with_dev_mod(&players)
        .boot()
        .expect("the set boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-rope:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Roper",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 40)
        .unwrap();
    Rig {
        server,
        presser,
        dirs: vec![skel, grapple, standins, players],
        _tmp: tmp,
    }
}

/// The session's modules loaded for a client, as the native host loads its copy.
fn client_orchestrator(rig: &Rig) -> manifold_wasm_host::ModOrchestrator {
    let dev = manifold_modloader::dev_mods::DevModDirs::new(rig.dirs.clone(), None)
        .load()
        .unwrap();
    let empty = tempfile::tempdir().unwrap();
    let local = manifold_wasm_host::resolve_local_modules(
        &[],
        empty.path(),
        &dev,
        &manifold_modloader::PreviewOptIn::none(),
        &manifold_modloader::ConsentPolicy::ApprovedByInstall,
    )
    .unwrap();
    let wasm = manifold_wasm_host::WasmHostEngine::new().unwrap();
    let client_mods = Box::leak(Box::new(tempfile::tempdir().unwrap()));
    let engine = rig.server.engine();
    manifold_wasm_host::ModOrchestrator::load_client_set(
        &wasm,
        &local.set,
        client_mods.path(),
        registry(engine),
        engine.bridged_component_registry(),
        None,
    )
    .expect("the client side loads")
}

/// The host's own assembly (`NativeGame::client_bridged_registry`, without a game's
/// specs: the engine's and the platform's), and bridges for the skeleton's two
/// client-only resources, which the session's engine does not register (the
/// skeleton's instrumentation, not what a compiled client component uses).
fn registry(
    engine: &manifold_engine::Engine,
) -> std::sync::Arc<manifold_engine::bridged_resource::BridgedResourceRegistry> {
    use manifold_engine::bridged_resource::{BridgedResourceRegistry, BridgedResourceSpec};
    let combined = manifold_client_state::bridged_specs::combined_client_bridged_registry(engine);
    let own = ["patina-rope-skeleton:seen", "patina-rope-skeleton:burn"];
    let missing: Vec<&str> = own
        .iter()
        .copied()
        .filter(|k| combined.get(tid(k)).is_none())
        .collect();
    eprintln!("stage0: the client registry lacks {missing:?}");
    let mut specs = combined.all_specs();
    for k in missing {
        specs.push(BridgedResourceSpec::bridged_dynamic(tid(k), k));
    }
    std::sync::Arc::new(BridgedResourceRegistry::from_specs(specs))
}

/// What a client world has that the presser's lacks, added; returns what was added.
fn prepare(world: &mut VoxelWorld) -> Vec<&'static str> {
    let mut added = Vec::new();
    if !world.contains_resource::<manifold_client_state::FrameClock>() {
        world.insert_resource(manifold_client_state::FrameClock::default());
        added.push("FrameClock");
    }
    if !world.contains_resource::<FrameShapes>() {
        world.insert_resource(FrameShapes::default());
        added.push("FrameShapes");
    }
    if !world.contains_resource::<DynResources>() {
        world.insert_resource(DynResources::new());
        added.push("DynResources");
    }
    let bag = world.resource_mut::<DynResources>();
    bag.set(
        tid("patina-rope-skeleton:seen"),
        postcard::to_stdvec(&Seen::default()).unwrap(),
        0,
    );
    bag.set(
        tid("patina-rope-skeleton:burn"),
        postcard::to_stdvec(&0u32).unwrap(),
        0,
    );
    added
}

fn seen(world: &VoxelWorld) -> Option<Seen> {
    let bytes = world
        .resource::<DynResources>()
        .get_bytes(tid("patina-rope-skeleton:seen"))?
        .to_vec();
    Some(postcard::from_bytes(&bytes).expect("Seen decodes"))
}

fn describe(world: &VoxelWorld) -> Vec<String> {
    let store = world.resource::<FrameShapes>();
    store
        .shapes(SKELETON)
        .iter()
        .map(|s| match s {
            FrameShape::Rope { from, to, .. } => format!(
                "rope {from:?} ({:?}) -> {to:?}",
                manifold_client_state::overlay::frame::resolve_point(world, from)
            ),
            FrameShape::Line { from, .. } => format!("line from {from:?}"),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_skeleton_client_component_draws_on_the_players_machine() {
    let mut rig = rig();
    let mut orch = client_orchestrator(&rig);
    let client_mods: Vec<String> = orch.mod_ids().map(str::to_owned).collect();
    eprintln!("stage0: client orchestrator mods {client_mods:?}");
    let has_hook = support::presser_part(&rig.presser, HOOK);
    eprintln!("stage0: the presser's body shows the hook: {has_hook:?}");
    let added = prepare(rig.presser.world_mut());
    eprintln!("stage0: added to the presser's world: {added:?}");

    let mut driver = manifold_host_core::ClientFrameDriver::new();
    for i in 0..3 {
        let report = driver.frame(
            &mut orch,
            rig.presser.world_mut(),
            manifold_host_core::FrameInput {
                dt_secs: 1.0 / 60.0,
                camera_shake: 1.0,
            },
        );
        eprintln!(
            "stage0: frame {i}: ran {:?} skipped {:?} off {:?} poisoned {:?}; stats {:?}",
            report.ran,
            report.skipped,
            report.switched_off,
            report.required_poisoned,
            driver.stats()
        );
    }
    let world = rig.presser.world();
    eprintln!("stage0: seen {:?}", seen(world));
    for line in describe(world) {
        eprintln!("stage0: shape {line}");
    }
    let shown = seen(world).expect("the frame systems ran and wrote `seen`");
    assert!(shown.frames >= 3, "{shown:?}");

    // The compiled grapple's anchor, set by a real predicted press (looking ahead and
    // down at the floor, as rung 7's test does) and read while the grapple is held (its
    // release ends the pull, which clears the anchor), as a frame system of another mod
    // reads it on the presser's machine.
    rig.presser.look(0.0, -0.3);
    rig.server
        .step_with_pressers(&mut [], &mut [&mut rig.presser], 10)
        .unwrap();
    for _ in 0..5 {
        rig.presser.hold(&["patina-grapple:grapple"]).unwrap();
        rig.server
            .step_with_pressers(&mut [], &mut [&mut rig.presser], 1)
            .unwrap();
    }
    let public = support::presser_part(&rig.presser, "patina-grapple:grapple--public");
    eprintln!("stage0: the presser shows the grapple's public part {public:?}");
    driver.frame(
        &mut orch,
        rig.presser.world_mut(),
        manifold_host_core::FrameInput {
            dt_secs: 1.0 / 60.0,
            camera_shake: 1.0,
        },
    );
    eprintln!(
        "stage0: after the press, seen {:?}",
        seen(rig.presser.world())
    );
}

/// Frame fuel with 1, 10 and 100 anchored hooks in view: the body's, and client
/// entities spawned here with the same part (the presser's world has no other
/// player's entities).
#[test]
fn a_frames_cost_by_ropes_in_view() {
    let mut rig = rig();
    let mut orch = client_orchestrator(&rig);
    prepare(rig.presser.world_mut());
    let hook = postcard::to_stdvec(&(true, 4.0f32, 3.0f32, 6.0f32)).unwrap();
    let mut driver = manifold_host_core::ClientFrameDriver::new();
    let mut spawned = 1usize;
    for n in [1usize, 10, 100] {
        while spawned < n {
            let mut bag = manifold_engine::DynComponents::new();
            bag.set(tid(HOOK), hook.clone(), 0);
            let world = rig.presser.world_mut();
            world.spawn((
                manifold_ecs::Tracked::new(manifold_player::components::Position(glam::Vec3::new(
                    spawned as f32,
                    2.0,
                    0.0,
                ))),
                bag,
            ));
            spawned += 1;
        }
        let mut fuel = 0u64;
        let started = Instant::now();
        const FRAMES: u64 = 30;
        for _ in 0..FRAMES {
            driver.frame(
                &mut orch,
                rig.presser.world_mut(),
                manifold_host_core::FrameInput {
                    dt_secs: 1.0 / 60.0,
                    camera_shake: 1.0,
                },
            );
            fuel += driver.stats().last_frame_fuel;
        }
        let took = started.elapsed() / FRAMES as u32;
        let world = rig.presser.world();
        eprintln!(
            "stage0: {n} hooks: fuel a frame {} ({} a rope), {:?} a frame; seen {:?}; shapes {}",
            fuel / FRAMES,
            fuel / FRAMES / n as u64,
            took,
            seen(world).map(|s| (s.hooks, s.ropes, s.draw_error, s.mark_error)),
            world.resource::<FrameShapes>().shapes(SKELETON).len()
        );
    }
}

fn one_frame(
    driver: &mut manifold_host_core::ClientFrameDriver,
    orch: &mut manifold_wasm_host::ModOrchestrator,
    presser: &mut Presser,
) {
    driver.frame(
        orch,
        presser.world_mut(),
        manifold_host_core::FrameInput {
            dt_secs: 1.0 / 60.0,
            camera_shake: 1.0,
        },
    );
}

/// A client code reload that adds a frame system (the skeleton's `reloaded` build),
/// as the native host's `reload_client_code` makes it: does the frame walk run it?
#[test]
fn a_reload_that_adds_a_frame_system() {
    let mut rig = rig();
    let mut orch = client_orchestrator(&rig);
    prepare(rig.presser.world_mut());
    let mut driver = manifold_host_core::ClientFrameDriver::new();
    one_frame(&mut driver, &mut orch, &mut rig.presser);
    let before = driver.stats().systems_run;

    let skel = rig.dirs[0].clone();
    let reloaded = repo()
        .join("e2e/manifold/probe-mods/rope-skeleton/patina_rope_skeleton.reloaded.component.wasm");
    std::fs::copy(&reloaded, skel.join(COMPONENT)).expect("the reloaded build exists");
    let bytes = std::fs::read(skel.join(COMPONENT)).unwrap();
    let summary =
        manifold_modloader::contract_summary::ContractSummary::from_component(&bytes).unwrap();
    std::fs::write(skel.join("contract.toml"), summary.to_toml()).unwrap();
    let module = manifold_modloader::dev_mods::reread(&skel).expect("the folder rereads");
    let wasm = manifold_wasm_host::WasmHostEngine::new().unwrap();
    orch.reload_mod(
        &wasm,
        &module.bytes_source(),
        &module.manifest,
        manifold_engine::WorldId::SINGLEPLAYER_SERVER,
        manifold_wasm_host::Side::Client,
        None,
    )
    .expect("the client code reloads");
    one_frame(&mut driver, &mut orch, &mut rig.presser);
    let after = driver.stats().systems_run - before;
    let mut fresh = manifold_host_core::ClientFrameDriver::new();
    one_frame(&mut fresh, &mut orch, &mut rig.presser);
    eprintln!(
        "stage0: frame systems run a frame: {before} before the reload, {after} after it with the \
         same driver, {} with a fresh driver",
        fresh.stats().systems_run
    );
}
