//! Rung 12, stage 0: what the engine does with a creature's brain before this
//! compiler builds a hook. Nothing here is the compiler's: a data pack gives the
//! magpie's brain in the engine's own form, and a native script port (the engine's
//! `AiScriptPort`, as its own `hooks_tests.rs` installs one) counts the calls the
//! brain makes. The counts set the spec's cost model (`specs/rung-12.md`, section 4),
//! so they are printed, not gated.
//!
//! - `the_corpus_brain_is_refused`: the corpus's brain file, as `magpie.brain.ron`
//!   writes it (its impulse beside the brain's fields, `carry` presented without
//!   `presentation_activities`), is not one the engine loads.
//! - `score_calls_a_tick`: a magpie with ten drops in reach, at Full and at Reduced
//!   detail, with the drops liked (a score of 1) and dull (0), with and without a
//!   fallback activity: how many times a tick the brain asks its score, and what it
//!   runs.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use manifold_ai::api::trace::ExitCode;
use manifold_ai::memory::Memories;
use manifold_ai::script::{HookError, Poll, ScriptTarget, SlotShape, TaskCall, TaskStep};
use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use manifold_server_state::ai::{AiScriptBudget, AiScriptPort, HookCall, HookId, LinkError, Spent};
use support::{player_pack, write};

const PACK: &str = "patina-e2e-magpie";

/// The example's brain, in the engine's form: the impulse inside `Full`, `carry`
/// declared as a presentation activity. `{FALLBACK}` is an idle activity and the
/// brain's `fallback`, or nothing.
const BRAIN: &str = r#"Brain(
    id: "patina-e2e-magpie:{ID}",
    senses: [
        Items(radius: 16.0, interval_ticks: 20, write: "patina-e2e-magpie:shiny_drop", filter: Unreserved),
        Damage,
    ],
    memories: ["patina-e2e-magpie:shiny_drop", "patina-e2e-magpie:friend", "manifold:last_hurt_by"],
    lod: Some("patina-e2e-magpie:ambient"),
    awareness: Some("patina-e2e-magpie:creature"),
    presentation_activities: ["idle", "carry"],
    kind: Some(Full(keep_ratio: 0.9, {FALLBACK_KEY}
        impulses: [(on: Event([Memory("patina-e2e-magpie:friend")]),
                    activity: Some("patina-e2e-magpie:follow_friend"), rank: 4)],
        activities: [
        (id: "patina-e2e-magpie:steal", tree: "patina-e2e-magpie:magpie_steal", rank: Fixed(2),
         targets: Memory("patina-e2e-magpie:shiny_drop"),
         considerations: [
             (input: Script("shininess"), max: 1.0, curve: Preset("manifold:linear")),
             (input: TargetDistance, max: 16.0, curve: Preset("manifold:inverse_linear")),
         ]),
        (id: "patina-e2e-magpie:follow_friend", tree: "patina-e2e-magpie:follow", rank: Fixed(1),
         targets: Memory("patina-e2e-magpie:friend")),
        (id: "patina-e2e-magpie:flee", tree: "patina-e2e-magpie:flee", rank: Fixed(3), targets: None,
         considerations: [(input: MemoryAge("manifold:last_hurt_by"), max: 6.0,
                           curve: Preset("manifold:inverse_linear"))]),
        {FALLBACK}
    ])),
)"#;

/// The corpus's own form (`examples/scripts/07-creature-hook/magpie.brain.ron`),
/// with this pack's keys.
const CORPUS_BRAIN: &str = r#"Brain(
    id: "patina-e2e-magpie:magpie",
    senses: [
        Items(radius: 16.0, interval_ticks: 20, write: "patina-e2e-magpie:shiny_drop", filter: Unreserved),
        Damage,
    ],
    memories: ["patina-e2e-magpie:shiny_drop", "patina-e2e-magpie:friend", "manifold:last_hurt_by"],
    lod: Some("patina-e2e-magpie:ambient"),
    impulses: [(on: Event([Memory("patina-e2e-magpie:friend")]), activity: Some("patina-e2e-magpie:follow_friend"), rank: 4)],
    kind: Some(Full(keep_ratio: 0.9, activities: [
        (id: "patina-e2e-magpie:steal", tree: "patina-e2e-magpie:magpie_steal", rank: Fixed(2),
         targets: Memory("patina-e2e-magpie:shiny_drop"),
         considerations: [
             (input: Script("shininess"), max: 1.0, curve: Preset("manifold:linear")),
             (input: TargetDistance, max: 16.0, curve: Preset("manifold:inverse_linear")),
         ]),
        (id: "patina-e2e-magpie:follow_friend", tree: "patina-e2e-magpie:follow", rank: Fixed(1),
         targets: Memory("patina-e2e-magpie:friend")),
        (id: "patina-e2e-magpie:flee", tree: "patina-e2e-magpie:flee", rank: Fixed(3), targets: None,
         considerations: [(input: MemoryAge("manifold:last_hurt_by"), max: 6.0,
                           curve: Preset("manifold:inverse_linear"))]),
    ])),
)"#;

const TREES: &str = r#"[
    StateTree(
        id: "patina-e2e-magpie:magpie_steal",
        root: Sequence(name: "steal", hold: true, steps: [
            State(name: "claim", tasks: [Claim(target: Memory("patina-e2e-magpie:shiny_drop"))]),
            State(name: "grab", complete_when: Some(All), tasks: [
                MoveTo(target: Memory("patina-e2e-magpie:shiny_drop"), stop_within: 0.8, fail_on: [TargetGone]),
                PickUp(item: Memory("patina-e2e-magpie:shiny_drop"), reach: 1.2, socket: "mouth"),
            ]),
            State(name: "fly_home", presents: Some("carry"),
                  tasks: [MoveTo(target: Script("nest"), stop_within: 1.0)]),
            State(name: "hide", tasks: [Script("hide_treasure")]),
        ]),
    ),
    StateTree(id: "patina-e2e-magpie:follow",
              root: State(name: "follow", tasks: [Follow(target: Target, band: (2.0, 4.0))])),
    StateTree(id: "patina-e2e-magpie:flee",
              root: State(name: "flee", tasks: [Wait(seconds: 2.0)])),
    StateTree(id: "patina-e2e-magpie:idle",
              root: State(name: "idle", tasks: [Wait(seconds: 100.0)])),
]"#;

const MEMORIES: &str = r#"[
    MemoryKind(id: "patina-e2e-magpie:shiny_drop", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "patina-e2e-magpie:friend", value: Entity, persist: true),
]"#;

const LOD: &str = r#"LodProfile(id: "patina-e2e-magpie:ambient", full_radius: 48.0,
    reduced_radius: 128.0, demote_after: 5.0, dormant: true, combat_hold: 10.0)"#;

/// A brain with senses names an awareness profile; the corpus's names none.
const AWARENESS: &str = r#"AwarenessProfile(
    id: "patina-e2e-magpie:creature",
    promote: { Suspicious: 0.20, Alert: 0.50, Engaged: 0.90 },
    demote_margin: 0.10,
    reaction: { Suspicious: 0.30, Alert: 0.60, Engaged: 0.25 },
    reaction_jitter: 0.20,
    hold: 4.0,
    decay_per_s: 0.08,
    forget_after: 30.0,
    engage_requires: [Sight, Touch, Damage],
    give_up: 15.0,
)"#;

const NAV_CLASS: &str = r#"NavClass(id: "patina-e2e-magpie:walker", width: 0.98, height: 0.98,
    medium: Walk(step: 0.5, jump: 1.0, max_drop: 3, gap: 1, can_swim: true, can_climb: true))"#;

const LOCOMOTION: &str = r#"LocomotionProfile(
    id: "patina-e2e-magpie:magpie",
    class: "patina-e2e-magpie:walker",
    body: (width: 0.4, height: 0.4),
    speed: (walk: 3.0, sprint: 6.5, swim: 1.5, climb: 0.0),
    step: 0.5, jump: 1.1, max_drop: 3, gap_jump: Auto, turn_rate_deg_per_s: 720.0,
    arrive_radius: 0.8, strafe: false, can_swim: true, malus: {},
    drop_malus: (free_blocks: 3, per_block: 12), search: (follow_range: 24),
    avoidance: Separation,
    knockback: (lock_ticks: 8, carry_decay_ground: 12.0, carry_decay_air: 0.5, carry_max: 80.0),
    mass_kg: 1.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    terminal_velocity: 30.0, stride: 0.6,
)"#;

const ARCHETYPES: &str = r#"[
    Archetype(id: "patina-e2e-magpie:magpie", persistence: Session,
        spatial_layers: ["patina-e2e-magpie:creature"], bounds_radius: 0.3,
        components: {
            "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
            "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
            "manifold-nav:locomotion": (profile: "patina-e2e-magpie:magpie"),
            "manifold-ai:brain": (def: "patina-e2e-magpie:magpie"),
        }),
    Archetype(id: "patina-e2e-magpie:magpie_idle", persistence: Session,
        spatial_layers: ["patina-e2e-magpie:creature"], bounds_radius: 0.3,
        components: {
            "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
            "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
            "manifold-nav:locomotion": (profile: "patina-e2e-magpie:magpie"),
            "manifold-ai:brain": (def: "patina-e2e-magpie:magpie_idle"),
        }),
    Archetype(id: "patina-e2e-magpie:item_drop", persistence: Saved,
        spatial_layers: ["patina-e2e-magpie:item"], bounds_radius: 0.25,
        components: { "manifold-sim:position": () }),
]"#;

const ITEMS: &str = r#"[ ItemKind(id: "patina-e2e-magpie:pebble", components: { "manifold:max_stack": 16 }) ]"#;

const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-magpie:item_drop")),
]) ]
"#;

/// The pack under `dir`, with `brains` as its brain file.
fn pack(dir: &Path, brains: &str) {
    player_pack(dir, PACK, &[], true);
    write(dir, "data/brains/magpie.ron", brains);
    write(dir, "data/state_trees/magpie.ron", TREES);
    write(dir, "data/memories/magpie.ron", MEMORIES);
    write(dir, "data/ai_lod/ambient.ron", LOD);
    write(dir, "data/awareness/creature.ron", AWARENESS);
    write(dir, "data/nav_classes/walker.ron", NAV_CLASS);
    write(dir, "data/locomotion/magpie.ron", LOCOMOTION);
    write(dir, "data/archetypes/magpie.ron", ARCHETYPES);
    write(dir, "data/spatial-layers/creature.ron", "SpatialLayer(id: \"patina-e2e-magpie:creature\")\n");
    write(dir, "data/spatial-layers/item.ron", "SpatialLayer(id: \"patina-e2e-magpie:item\")\n");
    write(dir, "data/items/pebble.ron", ITEMS);
    write(dir, "data/gameplay/config.update.ron", DROP_CONFIG);
}

/// Both brains, in the engine's form.
fn brains() -> String {
    let plain = BRAIN
        .replace("{ID}", "magpie")
        .replace("{FALLBACK_KEY}", "")
        .replace("{FALLBACK}", "");
    let idle = BRAIN
        .replace("{ID}", "magpie_idle")
        .replace("{FALLBACK_KEY}", "fallback: Some(\"patina-e2e-magpie:idle\"),")
        .replace(
            "{FALLBACK}",
            "(id: \"patina-e2e-magpie:idle\", tree: \"patina-e2e-magpie:idle\", rank: Fixed(0), targets: None),",
        );
    format!("[\n{plain},\n{idle},\n]\n")
}

/// The engine's port, answering every score with `score` and counting each call.
#[derive(Default)]
struct Counting {
    score: Mutex<f32>,
    /// (shape, tick) of every call, in order.
    calls: Mutex<Vec<(&'static str, u64)>>,
    /// The slots it was asked to link: name and shape.
    linked: Mutex<Vec<(String, SlotShape)>>,
}

impl AiScriptPort for Counting {
    fn resolve(
        &self,
        _: &VoxelWorld,
        _: u32,
        _: &str,
        name: &str,
        shape: SlotShape,
    ) -> Result<HookId, LinkError> {
        let mut linked = self.linked.lock().unwrap();
        linked.push((name.to_string(), shape));
        Ok(HookId(linked.len() as u32))
    }
    fn score(&self, call: &HookCall<'_>, _: &Memories) -> (Result<f32, HookError>, Spent) {
        self.calls.lock().unwrap().push(("score", call.now));
        (Ok(*self.score.lock().unwrap()), Spent { fuel: 500 })
    }
    fn condition(&self, call: &HookCall<'_>, _: &Memories) -> (Result<bool, HookError>, Spent) {
        self.calls.lock().unwrap().push(("condition", call.now));
        (Ok(false), Spent::default())
    }
    fn target(&self, call: &HookCall<'_>, _: &Memories) -> (Result<ScriptTarget, HookError>, Spent) {
        self.calls.lock().unwrap().push(("target", call.now));
        (Err(HookError::Unavailable), Spent::default())
    }
    fn task_start(
        &self,
        call: &HookCall<'_>,
        _: &mut Memories,
        _: &mut u64,
    ) -> (Result<(TaskCall, TaskStep), HookError>, Spent) {
        self.calls.lock().unwrap().push(("task_start", call.now));
        (Ok((TaskCall(1), TaskStep::handle(Poll::Done))), Spent::default())
    }
    fn task_resume(
        &self,
        call: &HookCall<'_>,
        _: TaskCall,
        _: Option<&[u8]>,
        _: &mut Memories,
        _: &mut u64,
    ) -> (Result<TaskStep, HookError>, Spent) {
        self.calls.lock().unwrap().push(("task_resume", call.now));
        (Ok(TaskStep::handle(Poll::Done)), Spent::default())
    }
    fn task_stop(
        &self,
        call: &HookCall<'_>,
        _: TaskCall,
        _: Option<&[u8]>,
        _: ExitCode,
        _: &mut Memories,
        _: &mut u64,
    ) -> (Result<(), HookError>, Spent) {
        self.calls.lock().unwrap().push(("task_stop", call.now));
        (Ok(()), Spent::default())
    }
}

struct Rig {
    server: Server,
    ada: Client,
    body: u64,
    _tmp: tempfile::TempDir,
}

fn boot(brains: &str) -> Result<Rig, String> {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(PACK);
    pack(&dir, brains);
    let booted = ModTest::at(&dir).boot().map_err(|e| format!("boot: {e}"))?;
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .map_err(|e| format!("serve: {e}"))?;
    let mut ada = server.join("ada").map_err(|e| format!("join: {e}"))?;
    for _ in 0..200 {
        server.step_with(&mut [&mut ada], 1).unwrap();
        if ada.player_id().is_some() {
            break;
        }
    }
    server.step_with(&mut [&mut ada], 5).unwrap();
    let peer = ada.player_id().ok_or("ada never joined")?;
    let body = support::body_of(&mut server, peer).ok_or("ada has no body")?;
    Ok(Rig {
        server,
        ada,
        body,
        _tmp: tmp,
    })
}

/// Ten drops of the pack's pebble around `at`, within 6 blocks.
fn drops(server: &mut Server, at: glam::Vec3) {
    server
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
            for i in 0..10 {
                let mut uids = manifold_item::ItemUidAllocator::unloaded();
                let stack = manifold_gameplay::loot::mint_output(
                    items,
                    &mut uids,
                    &manifold_item::ItemOutput::of("patina-e2e-magpie:pebble", 1),
                )
                .unwrap()
                .pop()
                .unwrap();
                let angle = i as f32 * 0.628;
                let p = at + glam::Vec3::new(3.0 + i as f32 * 0.3, 0.0, 0.0).rotate_y_by(angle);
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
                let params = manifold_engine::archetype::SpawnParams {
                    position: p,
                    extra: Some(extra),
                    ..Default::default()
                };
                manifold_engine::archetype::spawn_archetype(world, id, params).expect("it spawns");
            }
        })
        .unwrap();
}

trait RotateY {
    fn rotate_y_by(self, a: f32) -> Self;
}

impl RotateY for glam::Vec3 {
    fn rotate_y_by(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        glam::Vec3::new(self.x * c - self.z * s, self.y, self.x * s + self.z * c)
    }
}

/// The agent's running activity and detail tier.
fn state(server: &mut Server, agent: u64) -> (Option<String>, String) {
    server
        .with_world(move |world| {
            let e = Entity::from_bits(agent).unwrap();
            let activity = manifold_server_state::ai::activity(world, e).map(|a| a.key.to_string());
            let lod = world
                .hecs_ref()
                .get::<&manifold_ai::brain::Brain>(e.0)
                .map(|b| format!("{:?}", b.lod))
                .unwrap_or_else(|_| "no brain".into());
            (activity, lod)
        })
        .unwrap()
}

#[test]
fn the_corpus_brain_is_refused() {
    support::home();
    // The engine-form idle brain beside it, so only the corpus brain's own faults show.
    let both = brains();
    let idle = &both[both
        .find("Brain(\n    id: \"patina-e2e-magpie:magpie_idle\"")
        .expect("the idle brain")..];
    let corpus = format!("[\n{CORPUS_BRAIN},\n{idle}");
    match boot(&corpus) {
        Err(why) => println!("corpus form: refused at boot: {why}"),
        Ok(mut rig) => {
            let at = support::position(&mut rig.server, rig.body);
            let spawned = rig.server.with_world(move |world| {
                let templates = Arc::clone(
                    &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
                );
                templates.id("patina-e2e-magpie:magpie").map(|id| {
                    manifold_engine::archetype::spawn_archetype(
                        world,
                        id,
                        manifold_engine::archetype::SpawnParams {
                            position: at + glam::Vec3::new(2.0, 0.0, 0.0),
                            ..Default::default()
                        },
                    )
                    .map(|e| e.to_bits())
                    .map_err(|e| format!("{e:?}"))
                })
            });
            println!("corpus form: booted; spawning the magpie: {spawned:?}");
            rig.server.step_with(&mut [&mut rig.ada], 20).unwrap();
            for w in rig.server.warnings() {
                println!("warning: {w:?}");
            }
            for l in rig.server.log() {
                let text = format!("{l:?}");
                if text.contains("brain") || text.contains("ai:") || text.contains("impulses") {
                    println!("log: {text}");
                }
            }
        }
    }
}

#[test]
fn score_calls_a_tick() {
    support::home();
    let brains = brains();
    // (archetype, score, Full?)
    let cases: [(&str, f32, bool); 6] = [
        ("patina-e2e-magpie:magpie", 0.0, true),
        ("patina-e2e-magpie:magpie_idle", 0.0, true),
        ("patina-e2e-magpie:magpie", 1.0, true),
        ("patina-e2e-magpie:magpie", 0.0, false),
        ("patina-e2e-magpie:magpie_idle", 0.0, false),
        ("patina-e2e-magpie:magpie", 1.0, false),
    ];
    for (archetype, score, full) in cases {
        let mut rig = boot(&brains).unwrap_or_else(|e| panic!("the pack boots: {e}"));
        let port = Arc::new(Counting::default());
        *port.score.lock().unwrap() = score;
        {
            let port = Arc::clone(&port);
            rig.server
                .with_world(move |world| {
                    manifold_server_state::ai::install_script_host(
                        world,
                        port,
                        AiScriptBudget {
                            fuel_per_wu: 1_000,
                            fuel_cap: 200_000,
                        },
                    );
                })
                .unwrap();
        }
        let me = support::position(&mut rig.server, rig.body);
        let at = me + glam::Vec3::new(4.0, 0.0, 0.0);
        let magpie = support::spawn(&mut rig.server, archetype, at);
        drops(&mut rig.server, at);
        if !full {
            // Between the profile's full (48) and reduced (128) radii.
            support::place(&mut rig.server, rig.body, at + glam::Vec3::new(80.0, 0.0, 0.0));
        }
        // Settle: the sense's first look, selection, the tier.
        rig.server.step_with(&mut [&mut rig.ada], 80).unwrap();
        let from = rig.server.tick();
        port.calls.lock().unwrap().clear();
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        let window = 400u32;
        for _ in 0..window / 20 {
            rig.server.step_with(&mut [&mut rig.ada], 20).unwrap();
            let (activity, lod) = state(&mut rig.server, magpie);
            *seen
                .entry(format!("{} / {lod}", activity.unwrap_or_else(|| "none".into())))
                .or_default() += 20;
        }
        let calls = port.calls.lock().unwrap().clone();
        let mut by: BTreeMap<&str, usize> = BTreeMap::new();
        for (shape, _) in &calls {
            *by.entry(shape).or_default() += 1;
        }
        let scores = by.get("score").copied().unwrap_or(0);
        println!(
            "{archetype} score {score} {}: from tick {from}, {window} ticks: {scores} score calls \
             ({:.3} a tick); every call: {by:?}; activity / tier, ticks: {seen:?}",
            if full { "Full" } else { "Reduced" },
            scores as f64 / f64::from(window),
        );
        println!(
            "  linked: {:?}",
            port.linked.lock().unwrap().iter().collect::<Vec<_>>()
        );
    }
}
