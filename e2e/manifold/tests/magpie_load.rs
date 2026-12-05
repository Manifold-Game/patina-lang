//! Rung 12 under load (stage 9): what the magpie's hooks cost, in a headless
//! Manifold server. Fuel is the module's own instructions (the engine's work in a
//! host call is not fuel), deterministic, and gated at what was measured and a
//! tenth, rounded down. Times mean something only at release, the test binary
//! pinned to the laptop's full-speed cores (`taskset -c 0-3`) and the machine held
//! alone; they are printed, not gated.
//!
//! The magpie is the example's (`tests/mods/patina-magpie`), its model the engine's
//! fixture pet, as `magpie.rs` builds it.
//!
//! - `idle_among_dull_drops`: 1, 100 and 1,000 magpies around one player, every one
//!   with pebbles in reach (dull: `shininess` answers 0, so the steal is never
//!   chosen), over a fixed window of 2,400 ticks: score calls a tick, the hooks' fuel
//!   and work units over the window (gated) and a tick, the fuel a score call, the
//!   tiers, and the think step's time and a tick's step time (printed, from the
//!   server's own tick report). An idle brain's selection waits for its heartbeat
//!   (E18). The engine runs the 64 agents nearest a player at Full and the rest of a
//!   crowd Reduced (`AI_FULL_RANK`, horde scale), so past 64 most of the flock is
//!   Reduced: this is a flock near one player as the engine runs it.
//! - `a_score_call_by_part`: what a score call's fuel is made of, printed: the same
//!   magpie with `shininess` cut to its entry and an answer, then with the recall,
//!   then with the favourite's compare, then whole.
//! - `a_gift`: one `on given` run (the lift, `put_or_drop`, `remember`, `emit`), its
//!   fuel as the engine's cost ledger charges the handler.
//! - `each_task_run`: one magpie's steal, each hook run's fuel read from a tick
//!   whose only hook call it was: the `nest` target (asked every executed tick of the
//!   flight), the hide's start to its wait, its resume to done; then, hurt while the
//!   hide waits, its stop (a nugget's score asked in the same tick taken out at what
//!   one costs alone). Each is gated.
//! - `stealing`: 1, 100 and 1,000 magpies around one player, each with a nest of its
//!   own and nuggets in reach, over the window: the hooks' calls by name, their fuel
//!   and work units (gated), the nuggets hidden, the think step and a tick's step.
//!   While one carries, its steal's other targets are not candidates (E24).
//!
//! Run it one test at a time (`--test-threads 1`), at release, pinned.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MAGPIE: &str = "patina-magpie";
const PACK: &str = "patina-e2e-magpie";
const ARCHETYPE: &str = "patina-magpie:magpie";
const NEST: &str = "patina-magpie:nest";
const SETTINGS: &str = "patina-magpie:magpie--settings";
const PEBBLE: &str = "patina-magpie:pebble";
const COIN: &str = "base:copper_coin";
const NUGGET: &str = "base:gold_nugget";
/// The window the idle case is measured over, in ticks.
const WINDOW: u32 = 2_400;

/// Each run's fuel as measured at release (the first two against engine
/// `3d6c4da4b0`, two runs the same; the rest against `4c326d67a4`); each gate is a
/// tenth over, rounded down.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
/// Re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned): each
/// the lower of its pin and that run's measure, so no gate rose (criterion 4's cost
/// items: an item setting's key fetched when code reads it, into the module's answer area; the compare eight bytes at a time).
const RUNS: [(&str, u64); 7] = [
    ("a score call (shininess, a dull drop)", 2_797),
    ("on given (the lift, put_or_drop, remember, emit)", 2_469),
    ("a target call (nest, a setting's entity)", 1_913),
    (
        "a task's start to its wait (held, look_at, a play, the wait)",
        3_805,
    ),
    ("a task's resume to done (take, put, emit)", 4_122),
    ("a stop at the wait (its defer)", 3_155),
    ("a score call (shininess, the favourite)", 2_203),
];
/// The stealing case over the window, as measured against `97dc000041` (two runs,
/// the same): magpies, the hooks' fuel, their work units.
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
/// Re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned): each
/// the lower of its pin and that run's measure, so no gate rose (criterion 4's cost
/// items: as the runs above).
/// Re-set for ladder-on-base (2026-11-22, the orchestrator's call): the 1,000-magpie
/// row. On base data the flock runs under base-creatures' coordination config (claims
/// time out at 30 s, contested ones back off from 2 s to 16 s), and gets more done in
/// the window: 885 of 1,000 nuggets hidden, not 759, in 50,900 hook calls, not 43,627.
/// A hook call costs what it did (2,072 fuel against 2,077). The A/B: without that
/// config, on base data otherwise, the flock matches main to the call (43,605 calls,
/// 759 hidden, 90,379,066 fuel); base-items' moving drop and base-player's gravity
/// change nothing (90,632,014 and 139,803 before).
const STEALING: [(usize, u64, u64); 3] = [
    (1, 2_550_784, 4_024),
    (100, 21_106_497, 32_799),
    (1_000, 105_467_835, 162_773),
];
/// The idle case over the window, as measured: magpies, the hooks' fuel, their
/// work units.
/// Re-set by perf/cost-items (2026-11-21, engine `cf51a64ea5`, release, pinned): each
/// the lower of its pin and that run's measure, so no gate rose (criterion 4's cost
/// items: as the runs above; the work units as they were).
const IDLE: [(usize, u64, u64); 3] = [
    (1, 167_820, 240),
    (100, 15_229_665, 21_780),
    (1_000, 128_828_160, 182_400),
];

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// `got` held to the gate a tenth over `measured` (none while 0: not yet set).
fn gated(what: &str, got: u64, measured: u64) {
    if measured == 0 {
        eprintln!("gate: {what}: {got} (no gate yet)");
        return;
    }
    let gate = measured + measured / 10;
    eprintln!("gate: {what}: {got} (gate {gate}, measured {measured})");
    assert!(got <= gate, "{what}: {got} is over its gate {gate}");
}

const POCKETS: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-magpie:pockets",
        hosts: [Entity],
        audience: Owner,
        acl: Owner,
        sections: [
            Section(name: "hotbar", topology: List(9), selectable: true),
        ],
        aliases: {
            "main_hand": Selected(section: "hotbar", equipment_slot: Some("base:main_hand")),
        },
    ),
]
"#;

/// What the magpie builds on and the session loads: base-items' treasure and drop
/// archetype, and base-creatures' follow, flee, LOD and awareness, with what they need
/// (ladder-on-base).
fn base() -> Vec<std::path::PathBuf> {
    support::base_packs(&["base-items", "base-creatures"])
}

struct Rig {
    server: Server,
    ada: Client,
    body: u64,
    peer: u64,
    /// The floor under Ada's feet.
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The magpie mod built (its model the engine's fixture pet, as `magpie.rs`
/// writes it), served with the players' pack, and Ada.
fn rig() -> Rig {
    rig_with(|_| {})
}

/// [`rig`], with `edit` changing the mod's copy (its folder) before the build.
fn rig_with(edit: impl FnOnce(&std::path::Path)) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MAGPIE);
    copy_sources(MAGPIE, &dir);
    edit(&dir);
    let pet = manifold_model_fixture_gen::pet();
    let models = dir.join("assets/patina-magpie/models/creatures");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("magpie.glb"), &pet.glb).unwrap();
    std::fs::write(
        models.join("magpie.model.ron"),
        pet.recipe
            .expect("the pet has a recipe")
            .replace("fixtures:animations/pet", "patina-magpie:animations/magpie"),
    )
    .unwrap();
    Session::open(&dir, &base())
        .build()
        .unwrap_or_else(|e| panic!("the magpie compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &["\"manifold-item:container\": (layout: \"patina-e2e-magpie:pockets\")"],
        true,
    );
    support::write(&pack, "data/container_layouts/pockets.ron", POCKETS);
    // Its pockets' main hand is base-items' slot.
    support::players_on_base(&pack, &["base-items"]);
    let mut test = ModTest::at(&dir);
    for d in base() {
        test = test.with_dev_mod(d);
    }
    let mut server = test
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot")
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor"))
                .with_model_catalog(),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("Ada joins");
    server.step_with(&mut [&mut ada], 30).unwrap();
    let peer = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, peer).expect("Ada's body");
    let at = support::position(&mut server, body);
    let floor = ground(&mut server, at);
    Rig {
        server,
        ada,
        body,
        peer,
        at: glam::Vec3::new(at.x, floor, at.z),
        _tmp: tmp,
    }
}

/// The top of the floor under `at`.
fn ground(server: &mut Server, at: glam::Vec3) -> f32 {
    let (x, z) = (at.x.floor() as i32, at.z.floor() as i32);
    let mut y = at.y.floor() as i32;
    for _ in 0..64 {
        if server
            .block_at([x, y, z])
            .unwrap()
            .is_some_and(|b| b != "air" && !b.ends_with(":air"))
        {
            return (y + 1) as f32;
        }
        y -= 1;
    }
    panic!("no floor under {at}");
}

/// The places of `n` things on a square grid `spacing` apart, centred on `at`,
/// shifted by `offset`.
fn grid(n: usize, spacing: f32, at: glam::Vec3, offset: glam::Vec3) -> Vec<glam::Vec3> {
    let side = (n as f32).sqrt().ceil() as usize;
    let half = (side as f32 - 1.0) * spacing / 2.0;
    (0..n)
        .map(|i| {
            let (x, z) = ((i % side) as f32, (i / side) as f32);
            at + offset + glam::Vec3::new(x * spacing - half, 0.0, z * spacing - half)
        })
        .collect()
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server.step_with(&mut [&mut self.ada], ticks).unwrap();
    }

    /// One nest at `nest` and a magpie at each of `at`, every magpie's `nest` it,
    /// set up in one tick, before any thinks (an unset `nest` strikes the hook).
    fn magpies(&mut self, at: Vec<glam::Vec3>, nest: glam::Vec3) -> (Vec<u64>, u64) {
        self.server
            .with_world(move |world| {
                use manifold_engine::archetype::{
                    ArchetypeTemplates, SpawnParams, spawn_archetype,
                };
                let templates = Arc::clone(&world.resource::<Arc<ArchetypeTemplates>>());
                let spawn = |world: &mut manifold_ecs::VoxelWorld, key: &str, p: glam::Vec3| {
                    spawn_archetype(
                        world,
                        templates.id(key).expect("the archetype"),
                        SpawnParams {
                            position: p,
                            ..Default::default()
                        },
                    )
                    .expect("it spawns")
                };
                let n = spawn(world, NEST, nest);
                let nest_id = manifold_engine::entity_identity::durable_id(world, n);
                // A placed thing, by the engine's entity reference.
                let nest_ref = support::placed_reference(
                    world,
                    SETTINGS,
                    0,
                    manifold_engine::dyn_value::DynScalar::I64(nest_id as i64),
                );
                let mut edits = Vec::new();
                let mut out = Vec::new();
                for p in at {
                    let m = spawn(world, ARCHETYPE, p);
                    edits.push(manifold_server_state::settings::SettingEdit {
                        entity: manifold_engine::entity_identity::durable_id(world, m),
                        component: SETTINGS.into(),
                        field: 0,
                        change: manifold_server_state::settings::SettingChange::Set(
                            nest_ref.clone(),
                        ),
                        expect: None,
                    });
                    out.push(m.to_bits());
                }
                let batch = manifold_server_state::settings::SettingsBatch {
                    editor: manifold_server_state::settings::Editor::Host,
                    edits,
                };
                let applied = format!(
                    "{:?}",
                    manifold_server_state::settings::apply(world, &batch)
                );
                assert!(
                    applied.starts_with("Applied"),
                    "the nests are set: {applied}"
                );
                (out, n.to_bits())
            })
            .unwrap()
    }

    /// A magpie at each of `at`, each with a nest of its own `nest` off it, set up
    /// in one tick, before any thinks.
    fn nesting(&mut self, at: Vec<glam::Vec3>, nest: glam::Vec3) -> Vec<(u64, u64)> {
        self.server
            .with_world(move |world| {
                use manifold_engine::archetype::{
                    ArchetypeTemplates, SpawnParams, spawn_archetype,
                };
                let templates = Arc::clone(&world.resource::<Arc<ArchetypeTemplates>>());
                let spawn = |world: &mut manifold_ecs::VoxelWorld, key: &str, p: glam::Vec3| {
                    spawn_archetype(
                        world,
                        templates.id(key).expect("the archetype"),
                        SpawnParams {
                            position: p,
                            ..Default::default()
                        },
                    )
                    .expect("it spawns")
                };
                let mut edits = Vec::new();
                let mut out = Vec::new();
                for p in at {
                    let n = spawn(world, NEST, p + nest);
                    let m = spawn(world, ARCHETYPE, p);
                    // A placed thing, by the engine's entity reference.
                    let nest_ref = support::placed_reference(
                        world,
                        SETTINGS,
                        0,
                        manifold_engine::dyn_value::DynScalar::I64(
                            manifold_engine::entity_identity::durable_id(world, n) as i64,
                        ),
                    );
                    edits.push(manifold_server_state::settings::SettingEdit {
                        entity: manifold_engine::entity_identity::durable_id(world, m),
                        component: SETTINGS.into(),
                        field: 0,
                        change: manifold_server_state::settings::SettingChange::Set(nest_ref),
                        expect: None,
                    });
                    out.push((m.to_bits(), n.to_bits()));
                }
                let batch = manifold_server_state::settings::SettingsBatch {
                    editor: manifold_server_state::settings::Editor::Host,
                    edits,
                };
                let applied = format!(
                    "{:?}",
                    manifold_server_state::settings::apply(world, &batch)
                );
                assert!(
                    applied.starts_with("Applied"),
                    "the nests are set: {applied}"
                );
                out
            })
            .unwrap()
    }

    /// This tick's hook calls by name and the hooks' fuel.
    fn hooks_now(&mut self) -> (BTreeMap<String, u64>, u64) {
        self.server
            .with_world(|world| {
                let h = world.resource::<manifold_server_state::ai::AiHookReport>();
                (h.calls_by_hook.clone(), h.fuel)
            })
            .unwrap()
    }

    /// How many nuggets the containers of `nests` hold.
    fn hidden(&mut self, nests: Vec<u64>) -> u64 {
        self.server
            .with_world(move |world| {
                nests
                    .iter()
                    .map(|n| {
                        manifold_server_state::items::query::count_on(
                            world,
                            Entity::from_bits(*n).unwrap(),
                            NUGGET,
                            &manifold_item::ops::SectionSel::All,
                        )
                        .unwrap_or(0)
                    })
                    .sum()
            })
            .unwrap()
    }

    /// A pebble at each of `at`, left by nobody.
    fn pebbles(&mut self, at: Vec<glam::Vec3>) {
        self.drops(PEBBLE, at);
    }

    /// One `kind` at each of `at`, left by nobody.
    fn drops(&mut self, kind: &'static str, at: Vec<glam::Vec3>) {
        self.server
            .with_world(move |world| {
                let reg = manifold_gameplay::world::registries(world).expect("gameplay registries");
                let items = reg.items.as_ref().expect("item registries");
                let (policy, _) = reg.entity_death_policy().expect("the death policy");
                let templates = Arc::clone(
                    &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
                );
                let id = templates.id("base:item_drop").expect("the drop archetype");
                let tick = world.resource::<manifold_server_state::WorldTime>().tick;
                for p in at {
                    let mut uids = manifold_item::ItemUidAllocator::unloaded();
                    let stack = manifold_gameplay::loot::mint_output(
                        items,
                        &mut uids,
                        &manifold_item::ItemOutput::of(kind, 1),
                    )
                    .unwrap()
                    .pop()
                    .unwrap();
                    let extra = manifold_gameplay::loot::drop_components(
                        items,
                        manifold_gameplay::loot::DropSpawn {
                            position: p,
                            stack,
                            hold: Default::default(),
                            lifetime: None,
                            origin: manifold_item::drop::DropOrigin {
                                policy,
                                source: 0,
                                last_owner: None,
                            },
                            reserved_by: manifold_item::api::EntityRef::NONE,
                        },
                        tick,
                    )
                    .expect("a drop's components");
                    manifold_engine::archetype::spawn_archetype(
                        world,
                        id,
                        manifold_engine::archetype::SpawnParams {
                            position: p,
                            extra: Some(extra),
                            ..Default::default()
                        },
                    )
                    .expect("it spawns");
                }
            })
            .unwrap();
    }

    /// This tick's hooks (calls, fuel, work units, score calls by `shininess`,
    /// fallbacks), the AI's measured time, and how many agents are at Full.
    fn tick_report(&mut self) -> (u64, u64, u64, u64, u64, u64, usize) {
        self.server
            .with_world(|world| {
                let h = world.resource::<manifold_server_state::ai::AiHookReport>();
                let b = world.resource::<manifold_ai::budget::AiBudgetReport>();
                let shininess = h
                    .calls_by_hook
                    .iter()
                    .filter(|(k, _)| k.contains("shininess"))
                    .map(|(_, n)| *n)
                    .sum();
                let full = world
                    .hecs_ref()
                    .query::<&manifold_ai::brain::Brain>()
                    .iter()
                    .filter(|(_, b)| b.lod == manifold_ai::api::AiLod::Full)
                    .count();
                (
                    u64::from(h.calls),
                    h.fuel,
                    h.wu,
                    shininess,
                    h.fallbacks.iter().map(|f| u64::from(*f)).sum(),
                    b.measured_us.unwrap_or(0),
                    full,
                )
            })
            .unwrap()
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn idle_among_dull_drops() {
    support::home();
    for (n, fuel_gate, wu_gate) in IDLE {
        let mut r = rig();
        let at = r.at;
        let (spots, drops) = match n {
            1 => (
                vec![at + glam::Vec3::new(4.0, 0.0, 0.0)],
                grid(
                    10,
                    1.5,
                    at + glam::Vec3::new(4.0, 0.0, 0.0),
                    glam::Vec3::new(0.0, 0.0, 3.0),
                ),
            ),
            _ => (
                grid(n, 2.0, at, glam::Vec3::ZERO),
                grid(n, 2.0, at, glam::Vec3::new(1.0, 0.0, 1.0)),
            ),
        };
        let started = Instant::now();
        let (magpies, _nest) = r.magpies(spots, at + glam::Vec3::new(0.0, 0.0, -6.0));
        r.pebbles(drops);
        eprintln!(
            "idle {n}: {} magpies and their pebbles placed in {:?}",
            magpies.len(),
            started.elapsed()
        );
        // The first selections, the sense's first looks, the tiers.
        r.step(200);
        r.server.start_tick_report().unwrap();
        let (mut calls, mut fuel, mut wu, mut scores, mut fallbacks, mut ai_us) =
            (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        let mut wall = Duration::ZERO;
        let (mut least_full, mut full_ticks) = (usize::MAX, 0u64);
        for _ in 0..WINDOW {
            let t = Instant::now();
            r.step(1);
            wall += t.elapsed();
            let (c, f, w, s, fb, us, full) = r.tick_report();
            calls += c;
            fuel += f;
            wu += w;
            scores += s;
            fallbacks += fb;
            ai_us += us;
            least_full = least_full.min(full);
            full_ticks += full as u64;
        }
        let window = r.server.take_tick_report(40).unwrap();
        let think: u64 = window
            .report
            .systems
            .iter()
            .filter(|c| c.system.contains("think"))
            .map(|c| c.total_us)
            .sum();
        let step_ms = |q: usize| {
            let mut s = window.step_us.clone();
            s.sort_unstable();
            s.get(s.len().saturating_sub(1) * q / 100)
                .copied()
                .unwrap_or(0) as f64
                / 1000.0
        };
        let ticks = f64::from(WINDOW);
        eprintln!(
            "idle {n} ({}): {scores} score calls in {WINDOW} ticks ({:.3} a tick), {calls} hook \
             calls; fuel {fuel} ({:.1} a tick, {} a score call); work units {wu} ({:.2} a tick, \
             of the class's 720 floor); {fallbacks} fallbacks; at Full {:.1} of {n} on average \
             (at least {least_full}), the rest Reduced; the think step {:.1} us a tick; a tick's \
             step {:.2} ms median, {:.2} ms at the 99th; the harness's step {:.2} ms",
            profile(),
            scores as f64 / ticks,
            fuel as f64 / ticks,
            fuel.checked_div(scores).unwrap_or(0),
            wu as f64 / ticks,
            full_ticks as f64 / ticks,
            think as f64 / ticks,
            step_ms(50),
            step_ms(99),
            wall.as_secs_f64() * 1000.0 / ticks,
        );
        eprintln!("idle {n}: the AI block's own measured time read {ai_us} us in all");
        assert_eq!(
            least_full,
            n.min(64),
            "the 64 nearest the player thought at Full"
        );
        assert_eq!(fallbacks, 0, "no score took its default");
        assert_eq!(calls, scores, "only `shininess` was called");
        assert!(scores > 0, "it scored");
        if n == 1 {
            // One magpie, one drop kind: every call takes the same path. With
            // more, an entity's longer lasting id costs a little more to read.
            assert_eq!(fuel % scores, 0, "every score call costs the same");
            gated(RUNS[0].0, fuel / scores, RUNS[0].1);
        }
        gated(
            &format!("idle {n}: the hooks' fuel over the window"),
            fuel,
            fuel_gate,
        );
        gated(
            &format!("idle {n}: the hooks' work units over the window"),
            wu,
            wu_gate,
        );
        r.server.shutdown().unwrap();
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_score_call_by_part() {
    support::home();
    const RECALL: &str = "        if let friend = brain.recall(@patina-magpie:friend) {\n            if drop.dropped_by == friend { return 0.0 }   // never from a friend\n        }\n";
    const FAVOURITE: &str = "        if drop.kind == favourite { return 1.0 }\n";
    const LIKED: &str = "        if liked.contains(drop.kind) { return 0.6 }\n";
    let parts: [(&str, &[&str]); 4] = [
        ("the entry and an answer", &[RECALL, FAVOURITE, LIKED]),
        ("and the recall (no friend)", &[FAVOURITE, LIKED]),
        ("and `drop.kind == favourite`", &[LIKED]),
        ("and `liked.contains(drop.kind)`: whole", &[]),
    ];
    let mut before = 0;
    for (what, cut) in parts {
        let mut r = rig_with(|dir| {
            let file = dir.join("scripts/magpie.pta");
            let mut text = std::fs::read_to_string(&file).unwrap();
            for line in cut {
                assert!(text.contains(line), "the script has {line:?}");
                text = text.replace(line, "");
            }
            std::fs::write(file, text).unwrap();
        });
        let at = r.at;
        r.magpies(
            vec![at + glam::Vec3::new(4.0, 0.0, 0.0)],
            at + glam::Vec3::new(0.0, 0.0, -6.0),
        );
        r.pebbles(vec![at + glam::Vec3::new(6.0, 0.0, 0.0)]);
        r.step(100);
        let (mut calls, mut fuel) = (0, 0);
        for _ in 0..400 {
            r.step(1);
            let (c, f, ..) = r.tick_report();
            calls += c;
            fuel += f;
        }
        let each = fuel.checked_div(calls).unwrap_or(0);
        eprintln!(
            "a score call, {what} ({}): {each} fuel ({} more), over {calls} calls",
            profile(),
            each as i64 - before as i64
        );
        before = each;
        r.server.shutdown().unwrap();
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_gift() {
    support::home();
    let mut r = rig();
    let at = r.at;
    let (magpies, _nest) = r.magpies(
        vec![at + glam::Vec3::new(2.0, 0.0, 0.0)],
        at + glam::Vec3::new(2.0, 0.0, 6.0),
    );
    let magpie = magpies[0];
    r.step(20);
    r.server
        .with_world(|world| manifold_server_state::items::probe::give(world, "ada", COIN, 1))
        .unwrap()
        .expect("the coin is given");
    r.step(3);
    let body = r.body;
    r.server
        .with_world(move |world| {
            let tick = world.resource::<manifold_server_state::WorldTime>().tick;
            let hecs = world.hecs_ref();
            let mut s = hecs
                .get::<&mut manifold_ecs::Tracked<manifold_item::api::Selection>>(
                    Entity::from_bits(body).unwrap().0,
                )
                .expect("the body selects");
            s.get_mut(tick).selected[0].1 = Some(0);
        })
        .unwrap();
    r.step(3);
    let peer = r.peer;
    r.server
        .with_world(move |world| {
            let tick = world.resource::<manifold_server_state::WorldTime>().tick;
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(body).unwrap(),
                Entity::from_bits(magpie).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                Some(peer),
                tick,
            );
        })
        .unwrap();
    r.step(6);
    let rows = r
        .server
        .with_world(|world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            costs
                .labels(Some(MAGPIE))
                .iter()
                .map(|r| {
                    (
                        r.name.to_string(),
                        r.stats.calls,
                        r.stats.fuel,
                        r.stats.wall_us,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    eprintln!("the mod's cost ledger, by label ({}): {rows:#?}", profile());
    let (_, calls, fuel, wall_us) = rows
        .iter()
        .find(|(name, ..)| name.contains("given"))
        .cloned()
        .expect("the handler's row");
    assert_eq!(calls, 1, "one gift, one run");
    eprintln!("a gift: {fuel} fuel, {wall_us} us");
    gated(RUNS[1].0, fuel, RUNS[1].1);
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");
}

/// Every tick's hook calls by name and the hooks' fuel, `ticks` of them.
fn record(r: &mut Rig, ticks: u32) -> Vec<(BTreeMap<String, u64>, u64)> {
    (0..ticks)
        .map(|_| {
            r.step(1);
            r.hooks_now()
        })
        .collect()
}

/// The fuel of each tick whose only hook call was one call of `name`.
fn alone(ticks: &[(BTreeMap<String, u64>, u64)], name: &str) -> Vec<u64> {
    ticks
        .iter()
        .filter(|(calls, _)| calls.len() == 1 && calls.get(name) == Some(&1))
        .map(|(_, fuel)| *fuel)
        .collect()
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn each_task_run() {
    support::home();
    // One magpie, its nest 8 blocks off, a nugget 3 blocks off: its steal, flown
    // home and hidden.
    let mut r = rig();
    let at = r.at;
    let pairs = r.nesting(
        vec![at + glam::Vec3::new(4.0, 0.0, 0.0)],
        glam::Vec3::new(0.0, 0.0, 8.0),
    );
    r.drops(NUGGET, vec![at + glam::Vec3::new(7.0, 0.0, 0.0)]);
    let ticks = record(&mut r, 600);
    assert_eq!(r.hidden(vec![pairs[0].1]), 1, "the nugget is hidden");
    let scores = alone(&ticks, "shininess");
    let targets = alone(&ticks, "nest");
    // The hide's two calls, its start and its resume: where another hook was called
    // in the same tick, that call is taken out at what it costs alone (a target at
    // its dearest, a nugget's score).
    let nugget_score = *scores.first().expect("a nugget's score alone");
    let target = *targets.iter().max().expect("the target alone");
    let hides: Vec<(BTreeMap<String, u64>, u64, u64)> = ticks
        .iter()
        .filter(|(calls, _)| calls.contains_key("hide_treasure"))
        .map(|(calls, fuel)| {
            let others = calls.get("nest").copied().unwrap_or(0) * target
                + calls.get("shininess").copied().unwrap_or(0) * nugget_score;
            (calls.clone(), *fuel, fuel - others)
        })
        .collect();
    eprintln!(
        "each run ({}): a nugget's score {scores:?}; the nest target asked {} times alone, \
         fuel {:?}; the hide's ticks (calls, fuel, its own) {hides:?}",
        profile(),
        targets.len(),
        targets.iter().collect::<std::collections::BTreeSet<_>>(),
    );
    assert!(!targets.is_empty(), "the flight asked its target");
    assert_eq!(hides.len(), 2, "the hide's start and its resume");
    for (calls, ..) in &hides {
        assert!(
            calls
                .keys()
                .all(|k| ["hide_treasure", "nest", "shininess"].contains(&k.as_str())),
            "{calls:?}"
        );
        assert_eq!(calls["hide_treasure"], 1);
    }
    gated(RUNS[2].0, target, RUNS[2].1);
    gated(RUNS[3].0, hides[0].2, RUNS[3].1);
    gated(RUNS[4].0, hides[1].2, RUNS[4].1);
    r.server.shutdown().unwrap();

    // Again, hurt while the hide waits: it flees, and the hide is stopped there.
    let mut r = rig();
    let at = r.at;
    let pairs = r.nesting(
        vec![at + glam::Vec3::new(4.0, 0.0, 0.0)],
        glam::Vec3::new(0.0, 0.0, 8.0),
    );
    let magpie = pairs[0].0;
    r.drops(NUGGET, vec![at + glam::Vec3::new(7.0, 0.0, 0.0)]);
    let mut before = Vec::new();
    for _ in 0..600 {
        r.step(1);
        let now = r.hooks_now();
        let started = now.0.contains_key("hide_treasure");
        before.push(now);
        if started {
            break;
        }
    }
    r.step(4);
    let body = r.body;
    r.server
        .with_world(move |world| {
            let by = Entity::from_bits(body).unwrap();
            let p = world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(by.0)
                .unwrap()
                .get()
                .0;
            let rf = manifold_engine::entity_identity::entity_ref(world, by);
            let key = manifold_engine::entity_identity::durable_id(world, by);
            let t = world.resource::<manifold_server_state::WorldTime>().tick;
            world
                .resource_mut::<manifold_server_state::ai::AiStimuli>()
                .damage
                .entry(magpie)
                .or_default()
                .push((
                    t,
                    manifold_ai::perception::DamageStimulus {
                        attacker: Some((rf, key, p, true, manifold_ai::compile::Filter::HOSTILE)),
                        hit: None,
                        amount: 1.0,
                    },
                ));
        })
        .unwrap();
    let after = record(&mut r, 40);
    let stopped: Vec<&(BTreeMap<String, u64>, u64)> = after
        .iter()
        .filter(|(calls, _)| calls.contains_key("hide_treasure"))
        .collect();
    eprintln!(
        "a stop ({}): the ticks that called the hide: {stopped:?}",
        profile()
    );
    assert_eq!(stopped.len(), 1, "one stop");
    let (calls, fuel) = stopped[0];
    // A nugget's score asked in the same tick (the steal weighed again) is taken
    // out at what one costs alone.
    let nugget_score = *alone(&before, "shininess")
        .first()
        .expect("a nugget's score alone");
    let others = calls.get("shininess").copied().unwrap_or(0);
    assert_eq!(
        calls.len() - usize::from(others > 0),
        1,
        "only the stop and scores: {calls:?}"
    );
    let stop = fuel - others * nugget_score;
    gated(RUNS[5].0, stop, RUNS[5].1);
    gated(RUNS[6].0, nugget_score, RUNS[6].1);
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn stealing() {
    support::home();
    for (n, fuel_gate, wu_gate) in STEALING {
        let mut r = rig();
        let at = r.at;
        let (spots, nuggets) = match n {
            1 => (
                vec![at + glam::Vec3::new(4.0, 0.0, 0.0)],
                grid(
                    10,
                    1.5,
                    at + glam::Vec3::new(4.0, 0.0, 0.0),
                    glam::Vec3::new(0.0, 0.0, 3.0),
                ),
            ),
            _ => (
                grid(n, 2.0, at, glam::Vec3::ZERO),
                grid(n, 2.0, at, glam::Vec3::new(1.0, 0.0, 1.0)),
            ),
        };
        let count = nuggets.len() as u64;
        let pairs = r.nesting(spots, glam::Vec3::new(0.0, 0.0, -6.0));
        r.drops(NUGGET, nuggets);
        r.server.start_tick_report().unwrap();
        let (mut calls, mut fuel, mut wu) = (0u64, 0u64, 0u64);
        let mut by: BTreeMap<String, u64> = BTreeMap::new();
        let mut wall = Duration::ZERO;
        for _ in 0..WINDOW {
            let t = Instant::now();
            r.step(1);
            wall += t.elapsed();
            let (c, f, w, ..) = r.tick_report();
            calls += c;
            fuel += f;
            wu += w;
            for (k, v) in r.hooks_now().0 {
                *by.entry(k).or_default() += v;
            }
        }
        let window = r.server.take_tick_report(40).unwrap();
        let think: u64 = window
            .report
            .systems
            .iter()
            .filter(|c| c.system.contains("think"))
            .map(|c| c.total_us)
            .sum();
        let mut steps = window.step_us.clone();
        steps.sort_unstable();
        let median = steps.get(steps.len() / 2).copied().unwrap_or(0) as f64 / 1000.0;
        let hidden = r.hidden(pairs.iter().map(|p| p.1).collect());
        let ticks = f64::from(WINDOW);
        eprintln!(
            "stealing {n} ({}): {calls} hook calls in {WINDOW} ticks ({:.3} a tick), by hook \
             {by:?}; fuel {fuel} ({:.1} a tick); work units {wu} ({:.2} a tick, of the class's \
             720 floor); {hidden} of {count} nuggets hidden; the think step {:.1} us a tick; a \
             tick's step {median:.2} ms median; the harness's step {:.2} ms",
            profile(),
            calls as f64 / ticks,
            fuel as f64 / ticks,
            wu as f64 / ticks,
            think as f64 / ticks,
            wall.as_secs_f64() * 1000.0 / ticks,
        );
        assert!(hidden > 0, "they steal");
        if n <= 100 {
            assert_eq!(hidden, count, "every nugget hidden in the window");
        }
        gated(
            &format!("stealing {n}: the hooks' fuel over the window"),
            fuel,
            fuel_gate,
        );
        gated(
            &format!("stealing {n}: the hooks' work units over the window"),
            wu,
            wu_gate,
        );
        let problems = support::notices(&mut r.server);
        assert!(problems.is_empty(), "{problems:#?}");
        r.server.shutdown().unwrap();
    }
}
