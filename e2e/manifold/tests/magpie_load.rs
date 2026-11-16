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
//! - `stealing` and `each_task_run` wait on E22: the steal's flight (the `nest`
//!   target asked each executed tick) and the hide's start, resume and stop.
//!
//! Run it one test at a time (`--test-threads 1`), at release, pinned.

mod support;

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
const COIN: &str = "patina-magpie:copper_coin";
/// The window the idle case is measured over, in ticks.
const WINDOW: u32 = 2_400;

/// Each run's fuel as measured at release against engine `3d6c4da4b0` (two runs,
/// the same); each gate is a tenth over, rounded down.
const RUNS: [(&str, u64); 2] = [
    ("a score call (shininess, a dull drop)", 2_944),
    ("on given (the lift, put_or_drop, remember, emit)", 3_016),
];
/// The idle case over the window, as measured: magpies, the hooks' fuel, their
/// work units.
const IDLE: [(usize, u64, u64); 3] = [
    (1, 176_640, 240),
    (100, 16_030_080, 21_780),
    (1_000, 135_531_360, 182_400),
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
            "main_hand": Selected(section: "hotbar", equipment_slot: Some("patina-e2e-magpie:main_hand")),
        },
    ),
]
"#;
const HAND: &str = r#"[ Slot(id: "patina-e2e-magpie:main_hand", role: MainHand) ]
"#;
const DROP: &str = r#"Archetype(id: "patina-e2e-magpie:item_drop", persistence: Saved,
    spatial_layers: ["patina-e2e-magpie:item"], bounds_radius: 0.25,
    components: { "manifold-sim:position": () })
"#;
const DROP_LAYER: &str = "SpatialLayer(id: \"patina-e2e-magpie:item\")\n";
const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-magpie:item_drop")),
]) ]
"#;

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
    Session::open(&dir, &[])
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
    support::write(&pack, "data/equipment_slots/hand.ron", HAND);
    support::write(&pack, "data/archetypes/item_drop.ron", DROP);
    support::write(&pack, "data/spatial-layers/item.ron", DROP_LAYER);
    support::write(&pack, "data/gameplay/config.update.ron", DROP_CONFIG);
    let mut server = ModTest::at(&dir)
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
                let mut edits = Vec::new();
                let mut out = Vec::new();
                for p in at {
                    let m = spawn(world, ARCHETYPE, p);
                    edits.push(manifold_server_state::settings::SettingEdit {
                        entity: manifold_engine::entity_identity::durable_id(world, m),
                        component: SETTINGS.into(),
                        field: 0,
                        change: manifold_server_state::settings::SettingChange::Set(
                            manifold_engine::dyn_value::DynScalar::I64(nest_id as i64),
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

    /// A pebble at each of `at`, left by nobody.
    fn pebbles(&mut self, at: Vec<glam::Vec3>) {
        self.server
            .with_world(move |world| {
                let reg = manifold_gameplay::world::registries(world).expect("gameplay registries");
                let items = reg.items.as_ref().expect("item registries");
                let (policy, _) = reg.entity_death_policy().expect("the death policy");
                let templates = Arc::clone(
                    &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
                );
                let id = templates
                    .id("patina-e2e-magpie:item_drop")
                    .expect("the drop archetype");
                let tick = world.resource::<manifold_server_state::WorldTime>().tick;
                for p in at {
                    let mut uids = manifold_item::ItemUidAllocator::unloaded();
                    let stack = manifold_gameplay::loot::mint_output(
                        items,
                        &mut uids,
                        &manifold_item::ItemOutput::of(PEBBLE, 1),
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

#[test]
#[ignore = "waits on E22 (the steal keeps the target its PickUp took): the steal never reaches its flight home"]
fn stealing() {
    todo!("E22: 1, 100 and 1,000 magpies stealing nuggets over the window")
}

#[test]
#[ignore = "waits on E22 (the steal keeps the target its PickUp took): the hide never runs"]
fn each_task_run() {
    todo!(
        "E22: one target call (nest), the hide's start to its wait, its resume to done, a stop at the wait"
    )
}
