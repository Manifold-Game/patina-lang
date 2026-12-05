//! Rung 12 end to end: the magpie of `examples/scripts/07-creature-hook`, its
//! script as the example writes it (`tests/mods/patina-magpie`, with the mod's own
//! keys for what is the game's), in a real brain in a headless server, with players
//! who give it things. Its treasure, its follow and flee, its LOD and awareness, and
//! the ground's drops are the base library's (base-items, base-creatures). Its brain
//! is traced, so a test reads what it chose and why.
//!
//! - `a_magpie_leaves_dull_things`: a pebble near it scores 0 (`shininess`), so the
//!   steal is never chosen: no claim, no carry.
//! - `a_favourite_is_claimed_and_grabbed`: a nugget near it scores 1: the steal is
//!   chosen, claims the nugget and carries it in its mouth.
//! - `a_magpie_steals_its_favourite`: it flies the nugget home and hides it: in the
//!   nest, `hid` heard once with the nugget, the drop gone, nothing made or lost
//!   (E22: the steal keeps the target its own pick-up took while it carries it).
//! - `a_full_nest_gives_up`: the hide fails `full`; the take is undone with the
//!   failed put, and the `defer` lets the nugget go at the magpie's feet; the brain
//!   chooses again.
//! - `stopped_at_its_wait`: hurt while it waits, it flees; the hide is stopped at its
//!   wait and its `defer` drops the nugget; no `hid`.
//! - `a_task_lets_go_of_its_look`: the hide's `look_at` turns the head without
//!   holding it, and the look is let go when the task ends (E9).
//! - `a_restart_mid_task`: saved while the hide waits and restored: nothing resumes,
//!   the carry is released, and the brain chooses afresh.
//! - `an_unload_stops_the_task`: taken offline mid-wait, as a chunk leaving takes
//!   it, and brought back: the `defer` let the nugget go; nothing hidden.
//! - `a_gift_befriends`: a coin given goes into the nest (`on given`, the stack
//!   lifted from its crop, `put_or_drop`); `befriended` is heard; the giver is
//!   remembered as `friend` (their body) and the brain's impulse follows them. A
//!   diamond given to the full nest lands beside it. Nothing is made or lost.
//! - `a_gift_needs_item_edit`: the mod without `item.edit` in its `uses`: the gift's
//!   lift is refused in words, the coin stays in the crop, and nothing is remembered.
//! - `never_from_a_friend`: after Ada's gift, a nugget she dropped scores 0 and is
//!   left; one Bob dropped is claimed and carried.
//! - `never_from_a_friend_across_a_rejoin`: Ada leaves and joins again as herself
//!   (E23): her nuggets from before and after score 0 and are left; Bob's is taken.
//! - `the_hook_cost_is_the_ai_budgets`: the AI's hook report names `shininess` with
//!   its calls, fuel and work units.
//! - `a_skipped_score_is_zero`: at degradation 4 a Reduced magpie's score is skipped
//!   (traced as such) and counts 0: a nugget is left. At Full it is taken.
//! - `a_live_edit_of_a_hook`: `shininess` edited to like pebbles: after the reload
//!   the next selection steals the pebble it left.
//! - `a_magpie_is_followed_along` (creatures-1): its log hears the brain start the
//!   steal (`on brain.activity_changed`) and take up the nugget as its target (`on
//!   brain.target_changed`).
//! - `a_gift_is_remembered_as_its_kinds_say` (creatures-1): the gift's handler
//!   remembers a list of entities and a tick (two seconds ago, at the world's
//!   rate), pins the magpie awake (`brain.keep_awake = true`) and emits `spooked`,
//!   which the brain hears (`Event([Script("spooked")])`): one impulse fires.
//! - `the_engine_asks_in_a_session` (creatures-1 items 7 to 9, engine E1 to E3): the
//!   score asks the dropper's `Fan.bores()` on another entity, in `read` mode: a dull
//!   player's nugget is left, another's taken; a gift sets the magpie's style
//!   (`brain.style = @patina-magpie:tame`) and remembers a tag, and a later run reads
//!   both back by their keys.
//! - `a_despawned_magpies_stop_drops_its_own_writes_and_others_apply` (r7/proofs-4):
//!   the hide's `defer`, run as the despawned magpie's task stops, counts on the
//!   magpie's own var (dropped) and on a world component (applied), and lets go.
//! - `a_despawned_magpies_placement_where_no_chunk_is_loaded_is_refused` (r7/proofs-4):
//!   the stop's `world.drop` where no chunk is loaded fails the run at its line, and
//!   the nugget stays as it was carried, once.
//! - `the_profiler_shows_each_hooks_cost` (r7/proofs-4): a player watching the mod's
//!   scripts is sent the debug stream's `Scripts` cost frames, whose hook rows name
//!   `shininess` with its calls and work units.
//!
//! A gift is a use of the magpie's receiving volume with the stack in the giver's
//! main hand (`interaction::use_entity`, as the engine's own receiver test gives).
//! A drop a player left is made with that player as its last owner, as the engine's
//! E7 test makes one. A hurt is a damage stimulus from Ada, as the engine's own AI
//! tests deliver one: the `Damage` sense writes `manifold:last_hurt_by` and wakes
//! the brain's selection.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use manifold_ai::api::AgentKey;
use manifold_ai::api::trace::{FailCode, HookFallbackReason, TaskEvent, TraceRecord};
use manifold_ai::memory::MemoryValue;
use manifold_ecs::Entity;
use manifold_item::access::OwnerPrincipal;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload};

const MAGPIE: &str = "patina-magpie";
const PACK: &str = "patina-e2e-magpie";
const ARCHETYPE: &str = "patina-magpie:magpie";
const NEST: &str = "patina-magpie:nest";
const SETTINGS: &str = "patina-magpie:magpie--settings";
const LOG: &str = "patina-magpie:magpie_log";
const NUGGET: &str = "base:gold_nugget";
const COIN: &str = "base:copper_coin";
const DIAMOND: &str = "base:diamond";
const PEBBLE: &str = "patina-magpie:pebble";
const FRIEND: &str = "patina-magpie:friend";
const STEAL: &str = "patina-magpie:steal";
const FOLLOW: &str = "patina-magpie:follow_friend";
const FLEE: &str = "patina-magpie:flee";
/// The steal tree's `hide` state, as the trace numbers its states (the
/// sequence is 0).
const HIDE: u16 = 4;
/// A consideration's input of 1, as the trace writes it.
const ONE: u32 = 65_536;

/// The players' pockets: a hotbar whose selected slot is the main hand, so a
/// player holds what they give.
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

/// Write the magpie's model package into the mod at `dir`: the engine's fixture
/// pet (a model with a `mouth` socket), under the mod's ids, beside the graph the
/// mod keeps.
fn model(dir: &Path) {
    let pet = manifold_model_fixture_gen::pet();
    let models = dir.join("assets/patina-magpie/models/creatures");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("magpie.glb"), &pet.glb).unwrap();
    let recipe = pet
        .recipe
        .expect("the pet has a recipe")
        .replace("fixtures:animations/pet", "patina-magpie:animations/magpie");
    std::fs::write(models.join("magpie.model.ron"), recipe).unwrap();
}

/// The players' pack: a body with pockets (and `extra` parts) on base-player's, a
/// floor.
fn pack(dir: &Path, extra: &[&str]) {
    let mut parts = vec!["\"manifold-item:container\": (layout: \"patina-e2e-magpie:pockets\")"];
    parts.extend_from_slice(extra);
    player_pack(dir, PACK, &parts, true);
    // Its pockets' main hand is base-items' slot.
    support::players_on_base(dir, &["base-items"]);
    support::write(dir, "data/container_layouts/pockets.ron", POCKETS);
}

/// A player: their client, connection and body.
struct Player {
    client: Client,
    peer: u64,
    body: u64,
}

struct Rig {
    session: Session,
    server: Server,
    ada: Player,
    /// Others who joined.
    others: Vec<Player>,
    /// The floor under where Ada stands.
    at: glam::Vec3,
    tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    rig_with(|_| {})
}

/// The mod built after `edit` changed its copy (its folder), served with Ada.
fn rig_with(edit: impl FnOnce(&Path)) -> Rig {
    rig_with_parts(edit, &[])
}

/// [`rig_with`], the players' bodies carrying `parts` too.
fn rig_with_parts(edit: impl FnOnce(&Path), parts: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MAGPIE);
    copy_sources(MAGPIE, &dir);
    model(&dir);
    edit(&dir);
    let mut session = Session::open(&dir, &base());
    let built = session
        .build()
        .unwrap_or_else(|e| panic!("the magpie compiles: {e:#?}"));
    assert!(built.warnings.is_empty(), "{:#?}", built.warnings);
    eprintln!(
        "a full build of patina-magpie took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );
    pack(&tmp.path().join(PACK), parts);
    let (server, ada, at) = serve(tmp.path());
    Rig {
        session,
        server,
        ada,
        others: Vec::new(),
        at,
        tmp,
    }
}

/// Serve the mods built under `tmp`, the world saved under it too, with the
/// set's models loaded, and join Ada.
fn serve(tmp: &Path) -> (Server, Player, glam::Vec3) {
    serve_with(tmp, &[])
}

/// [`serve`], with `more` dev mods beside the base packs.
fn serve_with(tmp: &Path, more: &[std::path::PathBuf]) -> (Server, Player, glam::Vec3) {
    let mut test = ModTest::at(tmp.join(MAGPIE));
    for d in base().into_iter().chain(more.iter().cloned()) {
        test = test.with_dev_mod(d);
    }
    let booted = test
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor"))
                .with_model_catalog(),
        )
        .expect("a development session");
    // Every brain traced from its first think (a restored magpie's too).
    server
        .with_world(|world| {
            world
                .resource_mut::<manifold_ai::traces::DecisionTraces>()
                .all = true;
        })
        .unwrap();
    let ada = join(&mut server, "ada", &mut []);
    let at = support::position(&mut server, ada.body);
    let at = glam::Vec3::new(at.x, ground(&mut server, at), at.z);
    (server, ada, at)
}

/// Join a player named `name`, stepping `others` with them.
fn join(server: &mut Server, name: &str, others: &mut [&mut Client]) -> Player {
    let mut client = server.join(name).expect("they join");
    {
        let mut all: Vec<&mut Client> = others.iter_mut().map(|c| &mut **c).collect();
        all.push(&mut client);
        server.step_with(&mut all, 30).unwrap();
    }
    let peer = client.player_id().expect("joined");
    let body = support::body_of(server, peer).expect("their body");
    Player { client, peer, body }
}

/// The top of the floor under `at`: where a drop or a nest lies (neither falls).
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

/// A place `x` and `z` blocks off Ada's feet, on the floor.
fn v(x: f32, z: f32) -> glam::Vec3 {
    glam::Vec3::new(x, 0.0, z)
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        let mut clients: Vec<&mut Client> = std::iter::once(&mut self.ada.client)
            .chain(self.others.iter_mut().map(|p| &mut p.client))
            .collect();
        self.server.step_with(&mut clients, ticks).unwrap();
    }

    /// Step until `done` holds, at most `max` ticks; the ticks it took.
    fn until(&mut self, max: u32, what: &str, mut done: impl FnMut(&mut Rig) -> bool) -> u32 {
        for n in 0..max {
            if done(self) {
                return n;
            }
            self.step(1);
        }
        panic!(
            "{what}: not within {max} ticks; problems: {:#?}",
            support::notices(&mut self.server)
        );
    }

    /// Another player joins; their place in `others`.
    fn join(&mut self, name: &str) -> usize {
        let mut clients: Vec<&mut Client> = std::iter::once(&mut self.ada.client)
            .chain(self.others.iter_mut().map(|p| &mut p.client))
            .collect();
        let p = join(&mut self.server, name, &mut clients);
        self.others.push(p);
        self.others.len() - 1
    }

    /// A nest at `nest` and a magpie at `magpie` (each off Ada's feet) whose `nest`
    /// is it, set up in one tick, before the magpie thinks: a hook whose runs fail
    /// three times in a row (an unset `nest`) is struck for every agent. Its brain
    /// is traced.
    fn place(&mut self, magpie: glam::Vec3, nest: glam::Vec3) -> (u64, u64) {
        let (magpie, nest) = (self.at + magpie, self.at + nest);
        self.server
            .with_world(move |world| {
                use manifold_engine::archetype::{
                    ArchetypeTemplates, SpawnParams, spawn_archetype,
                };
                let templates = Arc::clone(&world.resource::<Arc<ArchetypeTemplates>>());
                let spawn = |world: &mut manifold_ecs::VoxelWorld, key: &str, at: glam::Vec3| {
                    spawn_archetype(
                        world,
                        templates
                            .id(key)
                            .unwrap_or_else(|| panic!("no archetype `{key}`")),
                        SpawnParams {
                            position: at,
                            ..Default::default()
                        },
                    )
                    .expect("it spawns")
                };
                let n = spawn(world, NEST, nest);
                let m = spawn(world, ARCHETYPE, magpie);
                let nest_id = manifold_engine::entity_identity::durable_id(world, n);
                let magpie_id = manifold_engine::entity_identity::durable_id(world, m);
                assert!(nest_id != 0 && magpie_id != 0, "both have lasting ids");
                // `nest` is the settings part's first field.
                let batch = manifold_server_state::settings::SettingsBatch {
                    editor: manifold_server_state::settings::Editor::Host,
                    edits: vec![manifold_server_state::settings::SettingEdit {
                        entity: magpie_id,
                        component: SETTINGS.into(),
                        field: 0,
                        // A placed thing, by the engine's entity reference.
                        change: manifold_server_state::settings::SettingChange::Set(
                            support::placed_reference(
                                world,
                                SETTINGS,
                                0,
                                manifold_engine::dyn_value::DynScalar::I64(nest_id as i64),
                            ),
                        ),
                        expect: None,
                    }],
                };
                let applied = format!(
                    "{:?}",
                    manifold_server_state::settings::apply(world, &batch)
                );
                assert!(applied.starts_with("Applied"), "the nest is set: {applied}");
                world
                    .resource_mut::<manifold_ai::traces::DecisionTraces>()
                    .watch(AgentKey(magpie_id));
                (m.to_bits(), n.to_bits())
            })
            .unwrap()
    }

    /// The uuid of the player whose body is `body`.
    fn uuid_of(&mut self, body: u64) -> [u8; 16] {
        let id = support::durable(&mut self.server, body);
        self.server
            .with_world(move |world| {
                world
                    .resource::<manifold_server_state::PlayerEntityIds>()
                    .rows()
                    .into_iter()
                    .find(|(_, b)| *b == id)
                    .map(|(u, _)| u.0)
                    .expect("the player's body is in the table")
            })
            .unwrap()
    }

    /// A drop of `count` `kind` at `at` (off Ada's feet), left by the player of
    /// body `by`, or by nobody.
    fn drop_at(&mut self, kind: &'static str, count: u32, at: glam::Vec3, by: Option<u64>) -> u64 {
        let owner = by.map(|b| self.uuid_of(b));
        let at = self.at + at;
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
                let mut uids = manifold_item::ItemUidAllocator::unloaded();
                let stack = manifold_gameplay::loot::mint_output(
                    items,
                    &mut uids,
                    &manifold_item::ItemOutput::of(kind, count),
                )
                .unwrap()
                .pop()
                .unwrap();
                let extra = manifold_gameplay::loot::drop_components(
                    items,
                    manifold_gameplay::loot::DropSpawn {
                        position: at,
                        stack,
                        hold: Default::default(),
                        lifetime: None,
                        origin: manifold_item::drop::DropOrigin {
                            policy,
                            source: 0,
                            last_owner: owner
                                .map(|u| OwnerPrincipal::Player(manifold_item::api::PlayerUuid(u))),
                        },
                        reserved_by: manifold_item::api::EntityRef::NONE,
                    },
                    tick,
                )
                .expect("a drop's components");
                let params = manifold_engine::archetype::SpawnParams {
                    position: at,
                    extra: Some(extra),
                    ..Default::default()
                };
                manifold_engine::archetype::spawn_archetype(world, id, params)
                    .expect("it spawns")
                    .to_bits()
            })
            .unwrap()
    }

    /// The drops on the ground: each one's entity, kind, count and where it is.
    fn drops(&mut self) -> Vec<(u64, String, u32, glam::Vec3)> {
        self.server
            .with_world(|world| {
                let regs = world
                    .resource::<manifold_server_state::items::ItemRegs>()
                    .clone();
                let hecs = world.hecs_ref();
                let mut out = Vec::new();
                for (e, d) in hecs.query::<&manifold_item::drop::ItemDrop>().iter() {
                    let at = hecs
                        .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(e)
                        .map(|p| p.get().0)
                        .unwrap_or(glam::Vec3::NAN);
                    out.push((
                        Entity(e).to_bits(),
                        regs.regs
                            .kind_key(d.stack.kind())
                            .unwrap_or("?")
                            .to_string(),
                        d.stack.count().get(),
                        at,
                    ));
                }
                out.sort_by_key(|d| d.0);
                out
            })
            .unwrap()
    }

    /// How many of `kind` lie on the ground.
    fn on_ground(&mut self, kind: &str) -> u64 {
        self.drops()
            .iter()
            .filter(|d| d.1 == kind)
            .map(|d| u64::from(d.2))
            .sum()
    }

    /// How many of `kind` the container of `entity` holds.
    fn holds(&mut self, entity: u64, kind: &'static str) -> u64 {
        self.server
            .with_world(move |world| {
                manifold_server_state::items::query::count_on(
                    world,
                    Entity::from_bits(entity).unwrap(),
                    kind,
                    &manifold_item::ops::SectionSel::All,
                )
            })
            .unwrap()
            .unwrap_or(0)
    }

    /// How many of `kind` there are: on the ground and in the containers of
    /// `holders`.
    fn total(&mut self, kind: &'static str, holders: &[u64]) -> u64 {
        let held: u64 = holders.iter().map(|h| self.holds(*h, kind)).sum();
        held + self.on_ground(kind)
    }

    /// Put `count` of `kind` in the container of `entity`, as a rule does.
    fn fill(&mut self, entity: u64, kind: &'static str, count: u32) {
        let done = self
            .server
            .with_world(move |world| {
                use manifold_item::api::{
                    ContainerRef, Destination, HostRef, ItemOp, OnRefused, Placement, SectionSel,
                    SourceClass, SourceReason,
                };
                use manifold_server_state::items::{
                    ItemActor, ItemOrigin, ItemTxn, submit_item_txn,
                };
                let e = Entity::from_bits(entity).unwrap();
                let id = manifold_engine::entity_identity::durable_id(world, e);
                let txn = ItemTxn {
                    actor: ItemActor::Rule(Some("patina-e2e".into())),
                    ops: vec![ItemOp::Give {
                        stack: manifold_item::ItemOutput::of(kind, count),
                        into: Placement::reject(Destination::Container {
                            container: ContainerRef::root(HostRef::Entity(id)),
                            sections: SectionSel::All,
                        }),
                        source: SourceReason::of(SourceClass::Give),
                        on_refused: OnRefused::Reject,
                    }],
                    key: None,
                    space: manifold_world::WorldSpaceId::DEFAULT,
                    peer: None,
                    origin: ItemOrigin::System("patina-e2e"),
                };
                submit_item_txn(world, txn)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
        done.expect("the items are given");
        self.step(3);
    }

    /// `count` of `kind` into the named player's pockets (the first slot that
    /// takes them), and the first slot selected, so they hold what is there.
    fn hold(&mut self, name: &'static str, body: u64, kind: &'static str, count: u32) {
        self.server
            .with_world(move |world| {
                manifold_server_state::items::probe::give(world, name, kind, count)
            })
            .unwrap()
            .expect("the items are given");
        self.step(3);
        self.server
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
        self.step(3);
    }

    /// The player of `body` (connected as `peer`) uses the magpie with what they
    /// hold: a gift.
    fn give(&mut self, body: u64, peer: u64, magpie: u64) {
        self.server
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
        self.step(6);
    }

    /// What the magpie's log heard: `hid`, the nuggets among them, `befriended`.
    fn log(&mut self, magpie: u64) -> Vec<i64> {
        support::ints(&support::part(&mut self.server, magpie, LOG))
    }

    /// The drop `magpie` carries, if any.
    fn carried(&mut self, magpie: u64) -> Option<u64> {
        self.server
            .with_world(move |world| {
                let key = manifold_engine::entity_identity::durable_id(
                    world,
                    Entity::from_bits(magpie).unwrap(),
                );
                world
                    .resource::<manifold_server_state::ai::AiCarry>()
                    .by_carrier
                    .get(&key)
                    .map(|(_, item)| item.entity)
            })
            .unwrap()
    }

    /// What `magpie` remembers of `kind`, as the engine holds it.
    fn memory(&mut self, magpie: u64, kind: &'static str) -> Option<MemoryValue> {
        self.server
            .with_world(move |world| {
                manifold_server_state::ai::recall(world, Entity::from_bits(magpie).unwrap(), kind)
                    .expect("the brain remembers that kind")
                    .map(|m| m.value)
            })
            .unwrap()
    }

    /// Every traced record of `magpie` so far, with its tick.
    fn trace(&mut self, magpie: u64) -> Vec<(u64, TraceRecord)> {
        self.server
            .with_world(move |world| {
                let key = AgentKey(manifold_engine::entity_identity::durable_id(
                    world,
                    Entity::from_bits(magpie).unwrap(),
                ));
                world
                    .resource::<manifold_ai::traces::DecisionTraces>()
                    .rings
                    .get(&key)
                    .map(|ring| {
                        ring.frames
                            .iter()
                            .flat_map(|f| f.records.iter().map(|r| (f.header.tick, r.clone())))
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .unwrap()
    }

    /// Whether the trace has a task event of the hide state matching `is`.
    fn hide_event(&mut self, magpie: u64, is: impl Fn(&TaskEvent) -> bool) -> bool {
        self.trace(magpie).iter().any(|(_, rec)| {
            matches!(rec, TraceRecord::Task { state, event, .. } if *state == HIDE && is(event))
        })
    }

    /// The steal's `shininess` inputs the trace holds for candidate drop `drop`:
    /// the consideration's input, 0 to [`ONE`].
    fn shininess_of(&mut self, magpie: u64, drop: u64) -> Vec<u32> {
        let key = support::durable(&mut self.server, drop);
        self.trace(magpie)
            .into_iter()
            .filter_map(|(_, r)| match r {
                TraceRecord::Candidate {
                    activity: 0,
                    target: Some(t),
                    considerations,
                    ..
                } if t == key => considerations.iter().find(|c| c.0 == 0).map(|c| c.1.0),
                _ => None,
            })
            .collect()
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "{problems:#?}");
    }
}

/// The agent's running activity.
fn activity(server: &mut Server, agent: u64) -> Option<String> {
    server
        .with_world(move |world| {
            manifold_server_state::ai::activity(world, Entity::from_bits(agent).unwrap())
                .map(|a| a.key.to_string())
        })
        .unwrap()
}

/// The lasting id a remembered entity names, if the value is one.
fn entity_id(m: &Option<MemoryValue>) -> Option<u64> {
    match m {
        Some(MemoryValue::Entity(e)) => Some(e.id),
        _ => None,
    }
}

/// The entity with lasting id `key`, if it is loaded.
fn found(server: &mut Server, key: u64) -> Option<u64> {
    server
        .with_world(move |world| {
            world
                .resource::<manifold_engine::entity_identity::EntityIds>()
                .get(key)
                .map(|e| e.to_bits())
        })
        .unwrap()
}

#[test]
fn a_magpie_leaves_dull_things() {
    support::home();
    let mut r = rig();
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let pebble = r.drop_at(PEBBLE, 1, v(7.0, 0.0), None);
    r.step(240);
    let weighed = r.shininess_of(magpie, pebble);
    assert!(!weighed.is_empty(), "the steal weighed the pebble");
    assert!(
        weighed.iter().all(|i| *i == 0),
        "a pebble scores 0: {weighed:?}"
    );
    assert!(
        !r.trace(magpie).iter().any(|(_, rec)| matches!(
            rec,
            TraceRecord::SelectEnd {
                chosen: Some((0, _)),
                ..
            }
        )),
        "the steal was never chosen"
    );
    assert_ne!(activity(&mut r.server, magpie).as_deref(), Some(STEAL));
    assert_eq!(r.carried(magpie), None);
    assert_eq!(r.on_ground(PEBBLE), 1, "the pebble is where it was");
    r.no_problems();
}

#[test]
fn a_favourite_is_claimed_and_grabbed() {
    support::home();
    let mut r = rig();
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(400, "the nugget is carried", |r| {
        r.carried(magpie) == Some(nugget)
    });
    assert!(
        r.shininess_of(magpie, nugget).contains(&ONE),
        "the nugget scores 1"
    );
    // The move ends the tick after its sibling pick-up.
    r.step(2);
    let succeeded = r
        .trace(magpie)
        .into_iter()
        .filter(|(_, rec)| {
            matches!(
                rec,
                TraceRecord::Task {
                    state: 1 | 2,
                    event: TaskEvent::Succeeded,
                    ..
                }
            )
        })
        .count();
    assert_eq!(succeeded, 3, "the claim, the move and the pick-up");
    r.no_problems();
}

#[test]
fn a_gift_befriends() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    r.step(20);
    r.hold("ada", ada, COIN, 1);
    assert_eq!(r.holds(ada, COIN), 1);

    // A coin given: into the nest, heard, remembered; the brain's impulse follows.
    r.give(ada, peer, magpie);
    assert_eq!(r.holds(nest, COIN), 1, "the coin is in the nest");
    assert_eq!(r.holds(magpie, COIN), 0, "and not left in the crop");
    assert_eq!(r.holds(ada, COIN), 0, "Ada's coin");
    assert_eq!(r.log(magpie)[2], 1, "`befriended` heard once");
    let ada_id = support::durable(&mut r.server, ada);
    assert_eq!(
        entity_id(&r.memory(magpie, FRIEND)),
        Some(ada_id),
        "Ada's body is its friend"
    );
    r.until(80, "it follows its friend", |r| {
        activity(&mut r.server, magpie).as_deref() == Some(FOLLOW)
    });
    r.no_problems();

    // The nest's one slot holds a coin: a diamond lands beside it, on the ground.
    r.hold("ada", ada, DIAMOND, 1);
    r.give(ada, peer, magpie);
    assert_eq!(r.holds(nest, DIAMOND), 0, "the nest is full");
    assert_eq!(r.holds(nest, COIN), 1);
    assert_eq!(r.holds(magpie, DIAMOND), 0, "not left in the crop");
    let nest_at = support::position(&mut r.server, nest);
    let beside = r
        .drops()
        .into_iter()
        .find(|d| d.1 == DIAMOND)
        .expect("the diamond is on the ground");
    assert!(
        beside.3.distance(nest_at) < 1.5,
        "beside the nest: {} from {nest_at}",
        beside.3
    );
    assert_eq!(r.log(magpie)[2], 2, "`befriended` heard again");
    assert_eq!(
        (
            r.total(COIN, &[ada, magpie, nest]),
            r.total(DIAMOND, &[ada, magpie, nest])
        ),
        (1, 1),
        "nothing made or lost"
    );
    r.no_problems();
}

/// A gift's lift needs `item.edit` (`beak.take()`). Since the build checks a mod's
/// `[permissions] uses` against its calls (criterion-5, P0445), a magpie whose `mod.toml`
/// doesn't list it isn't built: the error is at the take, and names the node. (Before, it
/// was built, and the engine refused the lift when the creature was given something; the
/// engine's refusal is its own tests'.)
#[test]
fn a_gift_needs_item_edit() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MAGPIE);
    copy_sources(MAGPIE, &dir);
    model(&dir);
    let toml = dir.join("mod.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let without = text.replace("uses = [\"item.edit\", ", "uses = [");
    assert_ne!(without, text);
    std::fs::write(toml, without).unwrap();
    let errors = Session::open(&dir, &base())
        .build()
        .expect_err("a magpie without `item.edit` isn't built");
    let script = std::fs::read_to_string(dir.join("scripts/magpie.pta")).unwrap();
    let line = support::line_of(&script, "beak.take()");
    assert!(
        errors
            .iter()
            .any(|e| e.starts_with(&format!("scripts/magpie.pta:{line}:"))
                && e.contains("P0445")
                && e.contains("item.edit")),
        "{errors:#?}"
    );
}
#[test]
fn never_from_a_friend() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    r.step(20);
    r.hold("ada", ada, COIN, 1);
    r.give(ada, peer, magpie);
    assert_eq!(r.holds(nest, COIN), 1);
    r.until(80, "it follows Ada", |r| {
        activity(&mut r.server, magpie).as_deref() == Some(FOLLOW)
    });

    // A nugget Ada dropped: weighed at 0, left.
    let hers = r.drop_at(NUGGET, 1, v(3.0, 3.0), Some(ada));
    r.step(200);
    let weighed = r.shininess_of(magpie, hers);
    assert!(!weighed.is_empty(), "the steal weighed Ada's nugget");
    assert!(
        weighed.iter().all(|i| *i == 0),
        "a friend's drop scores 0: {weighed:?}"
    );
    assert_eq!(r.carried(magpie), None);
    assert_ne!(activity(&mut r.server, magpie).as_deref(), Some(STEAL));

    // One Bob dropped, nearer: taken.
    let bob = r.join("bob");
    let bob_body = r.others[bob].body;
    let near = support::position(&mut r.server, magpie) - r.at;
    let his = r.drop_at(
        NUGGET,
        1,
        glam::Vec3::new(near.x + 1.0, 0.0, near.z),
        Some(bob_body),
    );
    r.until(400, "Bob's nugget is carried", |r| {
        r.carried(magpie) == Some(his)
    });
    assert!(r.shininess_of(magpie, his).contains(&ONE));
    assert!(
        r.drops().iter().any(|d| d.0 == hers),
        "Ada's nugget is still on the ground"
    );
    r.no_problems();
}

#[test]
fn never_from_a_friend_across_a_rejoin() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    r.step(20);
    r.hold("ada", ada, COIN, 1);
    r.give(ada, peer, magpie);
    assert_eq!(r.holds(nest, COIN), 1);
    let friend = support::durable(&mut r.server, ada);
    assert_eq!(entity_id(&r.memory(magpie, FRIEND)), Some(friend));

    // Bob keeps the world loaded; Ada drops a nugget and leaves.
    let bob = r.join("bob");
    let hers = r.drop_at(NUGGET, 1, v(3.0, -3.0), Some(ada));
    let identity = r.ada.client.identity();
    let gone = std::mem::replace(&mut r.ada, r.others.remove(bob));
    gone.client.leave();
    r.until(200, "Ada's body leaves", |r| {
        !support::alive(&mut r.server, ada)
    });
    r.step(200);
    let weighed = r.shininess_of(magpie, hers);
    assert!(
        !weighed.is_empty(),
        "the steal weighed her nugget while she was away"
    );
    assert!(weighed.iter().all(|i| *i == 0), "it scores 0: {weighed:?}");
    assert_eq!(r.carried(magpie), None, "and is left");
    assert_eq!(
        entity_id(&r.memory(magpie, FRIEND)),
        Some(friend),
        "she is still its friend"
    );

    // Ada joins again as herself: a new body, the same lasting id.
    let back = r.server.join_as("ada", &identity).expect("Ada joins again");
    let back_peer = back.player_id().expect("joined");
    r.others.push(Player {
        client: back,
        peer: back_peer,
        body: 0,
    });
    r.step(30);
    let body = support::body_of(&mut r.server, back_peer).expect("her new body");
    assert_ne!(body, ada, "a new body");
    assert_eq!(
        support::durable(&mut r.server, body),
        friend,
        "the same lasting id"
    );
    // Her new nugget, nearest the magpie (its sense keeps only the nearest).
    let near = support::position(&mut r.server, magpie) - r.at;
    let again = r.drop_at(
        NUGGET,
        1,
        glam::Vec3::new(near.x + 1.0, 0.0, near.z),
        Some(body),
    );
    r.step(200);
    for (what, drop) in [("before she left", hers), ("after she came back", again)] {
        let weighed = r.shininess_of(magpie, drop);
        assert!(!weighed.is_empty(), "her nugget {what} was weighed");
        assert!(weighed.iter().all(|i| *i == 0), "{what}: {weighed:?}");
    }
    assert_eq!(r.carried(magpie), None);

    // Bob's, nearer still: taken.
    let bob_body = r.ada.body;
    let near = support::position(&mut r.server, magpie) - r.at;
    let his = r.drop_at(
        NUGGET,
        1,
        glam::Vec3::new(near.x + 0.4, 0.0, near.z),
        Some(bob_body),
    );
    r.until(400, "Bob's nugget is carried", |r| {
        r.carried(magpie) == Some(his)
    });
    assert!(
        r.drops().iter().any(|d| d.0 == hers) && r.drops().iter().any(|d| d.0 == again),
        "both of Ada's nuggets are still on the ground"
    );
    r.no_problems();
}

#[test]
fn the_hook_cost_is_the_ai_budgets() {
    support::home();
    let mut r = rig();
    let (_magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _pebble = r.drop_at(PEBBLE, 1, v(7.0, 0.0), None);
    type Seen = (u64, u64, u64, BTreeMap<String, u64>, BTreeMap<String, u64>);
    let mut seen: Vec<Seen> = Vec::new();
    for _ in 0..200 {
        r.step(1);
        let report = r
            .server
            .with_world(|world| {
                let h = world.resource::<manifold_server_state::ai::AiHookReport>();
                let b = world.resource::<manifold_ai::budget::AiBudgetReport>();
                (
                    u64::from(h.calls),
                    h.fuel,
                    b.hook_wu,
                    h.calls_by_hook.clone(),
                    h.by_hook.clone(),
                )
            })
            .unwrap();
        if report.0 > 0 {
            seen.push(report);
        }
    }
    eprintln!("ticks with hook calls: {seen:#?}");
    let named: Vec<&Seen> = seen
        .iter()
        .filter(|s| s.3.keys().any(|k| k.contains("shininess")))
        .collect();
    assert!(!named.is_empty(), "a tick's report names shininess");
    for (calls, fuel, wu, calls_by, wu_by) in named {
        let n = *calls_by
            .iter()
            .find(|(k, _)| k.contains("shininess"))
            .unwrap()
            .1;
        let w = *wu_by
            .iter()
            .find(|(k, _)| k.contains("shininess"))
            .unwrap()
            .1;
        assert!(n >= 1 && *calls >= n, "its calls: {n} of {calls}");
        assert!(*fuel > 0, "its fuel");
        assert!(w >= 2 * n && *wu >= w, "its work units: {w} of {wu}");
    }
    r.no_problems();
}

/// H7: `/ai budget` prints a line per hook under the classes' totals, each hook's calls
/// and work units that tick by its name, as the hooks class's report has them.
#[test]
fn ai_budget_prints_a_line_per_hook() {
    support::home();
    let mut r = rig();
    let (_magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _pebble = r.drop_at(PEBBLE, 1, v(7.0, 0.0), None);
    let peer = r.ada.client.player_id().expect("ada's id");
    r.server
        .with_world(move |world| {
            world
                .resource_mut::<manifold_server_state::ConnectionPermission>()
                .set_level(peer, manifold_engine::PermissionLevel::Admin);
        })
        .unwrap();
    let mut line = None;
    for _ in 0..200 {
        r.ada.client.send_console("/ai budget");
        r.step(1);
        line = r
            .ada
            .client
            .console()
            .iter()
            .filter_map(|f| f.plain.clone())
            .flat_map(|text| text.lines().map(str::to_string).collect::<Vec<_>>())
            .find(|l| l.trim_start().starts_with("hook ") && l.contains("shininess"));
        if line.is_some() {
            break;
        }
    }
    let line = line.expect("a reply with the shininess hook's line");
    assert!(
        line.contains(" call(s), ") && line.ends_with(" WU"),
        "its calls and work units: {line}"
    );
    r.no_problems();
}

#[test]
fn a_skipped_score_is_zero() {
    support::home();
    let mut r = rig();
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    // Ada between the profile's full (48) and reduced (128) radii.
    let home = r.at;
    support::place(
        &mut r.server,
        r.ada.body,
        home + glam::Vec3::new(-80.0, 0.0, 0.0),
    );
    let force = |r: &mut Rig| {
        r.server
            .with_world(|world| {
                let tick = world.resource::<manifold_server_state::WorldTime>().tick;
                let s = world.resource_mut::<manifold_ai::budget::AiScheduler>();
                s.degradation.level = manifold_ai::budget::MAX_DEGRADATION;
                s.degradation.calm = 0;
                s.degradation.changed = tick;
            })
            .unwrap();
    };
    let lod = |r: &mut Rig| {
        r.server
            .with_world(move |world| {
                world
                    .hecs_ref()
                    .get::<&manifold_ai::brain::Brain>(Entity::from_bits(magpie).unwrap().0)
                    .map(|b| format!("{:?}", b.lod))
                    .unwrap_or_default()
            })
            .unwrap()
    };
    r.until(400, "the magpie is Reduced", |r| {
        force(r);
        lod(r) == "Reduced"
    });
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    for _ in 0..400 {
        force(&mut r);
        r.step(1);
    }
    assert_eq!(lod(&mut r), "Reduced", "it stayed Reduced");
    let skipped = r
        .trace(magpie)
        .iter()
        .filter(|(_, rec)| {
            matches!(
                rec,
                TraceRecord::HookFallback {
                    reason: HookFallbackReason::Skipped,
                    ..
                }
            )
        })
        .count();
    assert!(skipped > 0, "its score was skipped");
    let weighed = r.shininess_of(magpie, nugget);
    assert!(!weighed.is_empty(), "the nugget was a candidate");
    assert!(
        weighed.iter().all(|i| *i == 0),
        "and counted 0: {weighed:?}"
    );
    assert_eq!(r.carried(magpie), None, "the nugget is left");

    // Ada back: Full, and the score counts again.
    support::place(&mut r.server, r.ada.body, home);
    r.until(600, "the nugget is carried", |r| {
        r.carried(magpie) == Some(nugget)
    });
    r.no_problems();
}

#[test]
fn a_live_edit_of_a_hook() {
    support::home();
    let mut r = rig();
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let pebble = r.drop_at(PEBBLE, 1, v(7.0, 0.0), None);
    r.step(200);
    assert_eq!(r.carried(magpie), None, "a pebble is left");

    let text = r.session.file("magpie.pta");
    let edited = text.replace(
        "        if liked.contains(drop.kind) { return 0.6 }\n",
        "        if liked.contains(drop.kind) { return 0.6 }\n        if drop.kind == @patina-magpie:pebble { return 0.3 }\n",
    );
    assert_ne!(edited, text);
    let saved = r.session.save("magpie.pta", &edited).expect("it compiles");
    assert!(
        !saved.warnings.iter().any(|w| w.contains("P0970")),
        "a body edit needs no restart: {:#?}",
        saved.warnings
    );
    {
        let mut clients: Vec<&mut Client> = vec![&mut r.ada.client];
        reload::reloaded_with(&mut r.server, &mut clients, MAGPIE);
    }
    r.until(400, "the pebble is carried", |r| {
        r.carried(magpie) == Some(pebble)
    });
    let weighed = r.shininess_of(magpie, pebble);
    assert!(weighed.contains(&0), "before the edit, 0: {weighed:?}");
    assert!(
        weighed.iter().any(|i| (19_000..20_000).contains(i)),
        "after it, 0.3: {weighed:?}"
    );
    r.no_problems();
}

// ---- The steal to its end (E22) ----------------------------------------------------

#[test]
fn a_magpie_steals_its_favourite() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    let ada = r.ada.body;
    r.until(1_200, "the nugget is in the nest", |r| {
        r.holds(nest, NUGGET) == 1
    });
    r.step(5);
    assert_eq!(
        r.log(magpie),
        [1, 1, 0],
        "`hid` heard once, with the nugget"
    );
    assert!(!support::alive(&mut r.server, nugget), "the drop is gone");
    assert_eq!(
        r.total(NUGGET, &[ada, magpie, nest]),
        1,
        "nothing made or lost"
    );
    assert_eq!(r.carried(magpie), None);
    assert!(
        r.hide_event(magpie, |e| *e == TaskEvent::Succeeded),
        "the hide succeeded"
    );
    r.no_problems();
}

#[test]
fn a_full_nest_gives_up() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    r.fill(nest, COIN, 1);
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the hide fails `full`", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Failed(FailCode::Full))
    });
    r.step(2);
    assert_eq!(r.holds(nest, NUGGET), 0);
    assert_eq!(r.holds(nest, COIN), 1);
    assert_eq!(r.carried(magpie), None, "its defer let go");
    let feet = support::position(&mut r.server, magpie);
    let lies = r
        .drops()
        .into_iter()
        .find(|d| d.1 == NUGGET)
        .expect("the nugget is on the ground");
    assert!(
        lies.3.distance(feet) < 1.5,
        "at the magpie's feet: {} from {feet}",
        lies.3
    );
    assert_eq!(r.log(magpie)[0], 0, "nothing hidden");
    let trace = r.trace(magpie);
    let failed_at = trace
        .iter()
        .find(|(_, rec)| {
            matches!(
                rec,
                TraceRecord::Task {
                    event: TaskEvent::Failed(FailCode::Full),
                    ..
                }
            )
        })
        .map(|(t, _)| *t)
        .unwrap();
    assert!(
        trace
            .iter()
            .any(|(t, rec)| *t >= failed_at && matches!(rec, TraceRecord::SelectBegin { .. })),
        "the brain chooses again"
    );
    r.no_problems();
}

#[test]
fn stopped_at_its_wait() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the hide waits", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Enter)
    });
    r.step(4);
    // Hurt by Ada: a damage stimulus, which the `Damage` sense hears.
    let ada = r.ada.body;
    r.server
        .with_world(move |world| {
            let by = Entity::from_bits(ada).unwrap();
            let p = world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(by.0)
                .unwrap()
                .get()
                .0;
            let r = manifold_engine::entity_identity::entity_ref(world, by);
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
                        attacker: Some((r, key, p, true, manifold_ai::compile::Filter::HOSTILE)),
                        hit: None,
                        amount: 1.0,
                    },
                ));
        })
        .unwrap();
    r.until(40, "it flees", |r| {
        activity(&mut r.server, magpie).as_deref() == Some(FLEE)
    });
    // The engine traces no task exit when it halts an activity: the stop shows in
    // what its `defer` did. The carry outlives an activity's change, so its end is
    // the `defer`'s `drop_here`.
    assert_eq!(r.carried(magpie), None, "its defer dropped the nugget");
    assert_eq!(r.on_ground(NUGGET), 1);
    assert_eq!(r.holds(nest, NUGGET), 0);
    assert_eq!(r.log(magpie)[0], 0, "no `hid`");
    r.no_problems();
}

#[test]
fn a_task_lets_go_of_its_look() {
    support::home();
    let mut r = rig();
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    // (held from outside, the look intent set)
    let look = |r: &mut Rig| {
        r.server
            .with_world(move |world| {
                let e = Entity::from_bits(magpie).unwrap();
                let key = manifold_engine::entity_identity::durable_id(world, e);
                let held = world
                    .resource::<manifold_server_state::ai::AiHeldLooks>()
                    .0
                    .contains_key(&key);
                let intent = world
                    .hecs_ref()
                    .get::<&manifold_nav::api::MoveIntent>(e.0)
                    .map(|i| i.look_at.is_some())
                    .unwrap_or(false);
                (held, intent)
            })
            .unwrap()
    };
    r.until(1_200, "the hide looks at the nest", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Enter) && look(r).1
    });
    assert!(!look(&mut r).0, "a task's look is not held");
    r.until(200, "the hide ends", |r| {
        r.hide_event(magpie, |e| {
            matches!(
                e,
                TaskEvent::Succeeded | TaskEvent::Failed(_) | TaskEvent::Exit(_)
            )
        })
    });
    r.step(2);
    assert_eq!(
        look(&mut r),
        (false, false),
        "and is let go when the task ends"
    );
    r.no_problems();
}

#[test]
fn a_restart_mid_task() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the hide waits", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Enter)
    });
    r.step(4);
    let key = support::durable(&mut r.server, magpie);
    let nest_key = support::durable(&mut r.server, nest);
    let Rig {
        session,
        server,
        ada,
        tmp,
        ..
    } = r;
    drop(ada);
    server.shutdown().unwrap();
    let (server, ada, at) = serve(tmp.path());
    let mut r = Rig {
        session,
        server,
        ada,
        others: Vec::new(),
        at,
        tmp,
    };
    let magpie = found(&mut r.server, key).expect("the magpie is back");
    let nest = found(&mut r.server, nest_key).expect("the nest is back");
    // Nothing resumes: the brain chooses afresh, and its first task since the
    // restart is the steal's claim, never the hide; its pick-up succeeds, which it
    // wouldn't while still carrying. Beside its nest already, it hides the nugget
    // again from the start, once.
    r.until(600, "the nugget is in the nest", |r| {
        r.holds(nest, NUGGET) == 1
    });
    r.step(2);
    let tasks: Vec<(u16, u8, TaskEvent)> = r
        .trace(magpie)
        .into_iter()
        .filter_map(|(_, rec)| match rec {
            TraceRecord::Task { state, task, event } => Some((state, task, event)),
            _ => None,
        })
        .collect();
    assert_eq!(
        tasks.first().map(|t| t.0),
        Some(1),
        "the claim first: {tasks:?}"
    );
    assert!(
        tasks.contains(&(2, 1, TaskEvent::Succeeded)),
        "the pick-up succeeded, so the carry was released: {tasks:?}"
    );
    assert_eq!(r.log(magpie), [1, 1, 0], "`hid` once, after the restart");
    assert_eq!(r.on_ground(NUGGET), 0);
    assert_eq!(r.carried(magpie), None);
    r.no_problems();
}

#[test]
fn an_unload_stops_the_task() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the hide waits", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Enter)
    });
    r.step(4);
    let (key, nest_key) = (
        support::durable(&mut r.server, magpie),
        support::durable(&mut r.server, nest),
    );
    // Taken offline as a chunk leaving takes it (the engine's own E4 tests do
    // this; the harness can't evict a chunk in a test), then brought back.
    r.server
        .with_world(move |world| {
            manifold_server_state::entity_persistence::unload(
                world,
                Entity::from_bits(magpie).unwrap(),
            )
            .expect("unloaded");
            world.flush(manifold_ecs::Cause::Console);
        })
        .unwrap();
    r.step(5);
    assert!(found(&mut r.server, key).is_none(), "the magpie is gone");
    r.server
        .with_world(move |world| {
            manifold_server_state::entity_persistence::load_offline(world, key)
                .expect("loaded again");
            world.flush(manifold_ecs::Cause::Console);
        })
        .unwrap();
    r.step(5);
    let (magpie, nest) = (
        found(&mut r.server, key).expect("the magpie is back"),
        found(&mut r.server, nest_key).unwrap(),
    );
    assert_eq!(r.carried(magpie), None, "it carries nothing");
    assert_eq!(r.on_ground(NUGGET), 1, "the nugget is on the ground, once");
    assert_eq!(r.holds(nest, NUGGET), 0);
    assert_eq!(r.log(magpie)[0], 0, "no `hid`");
    r.no_problems();
}

// ---- Creatures, batch 1 (specs/creatures-1.md) -----------------------------------

/// The magpie with its log following its brain along [H6, H7; creatures-1]: the
/// log counts the steals the brain starts (`on brain.activity_changed`) and the
/// targets it takes up (`on brain.target_changed`); a gift pins it awake, remembers a
/// list of entities and a tick, and raises `spooked`, which the brain hears
/// (`Event([Script("spooked")])`): an impulse. The gift remembers no friend here, so
/// that impulse is the only one.
fn followed(dir: &Path) {
    let edit = |rel: &str, from: &str, to: &str| {
        let p = dir.join(rel);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(from), "{rel} has `{from}`");
        std::fs::write(&p, text.replacen(from, to, 1)).unwrap();
    };
    edit(
        "data/memories/magpie.ron",
        "    MemoryKind(id: \"patina-magpie:friend\", value: Entity, persist: true),\n",
        "    MemoryKind(id: \"patina-magpie:friend\", value: Entity, persist: true),\n    MemoryKind(id: \"patina-magpie:flock\", value: EntityList(3)),\n    MemoryKind(id: \"patina-magpie:fed\", value: Tick),\n",
    );
    edit(
        "data/brains/magpie.ron",
        "\"manifold:last_hurt_by\"]",
        "\"manifold:last_hurt_by\", \"patina-magpie:flock\", \"patina-magpie:fed\"]",
    );
    edit(
        "data/brains/magpie.ron",
        "activity: Some(\"patina-magpie:follow_friend\"), rank: 4)",
        "activity: Some(\"patina-magpie:follow_friend\"), rank: 4),\n                   (on: Event([Script(\"spooked\")]), activity: Some(\"patina-magpie:flee\"), rank: 5)",
    );
    edit(
        "scripts/magpie_log.pta",
        "    var befriended = 0\n",
        "    var befriended = 0
    var took = 0
    var chased = 0
    needs brain: Brain

    on brain.activity_changed(from: Activity?, to: Activity?) {
        if to == @patina-magpie:steal {
            took += 1
        }
    }

    on brain.target_changed(from: Entity?, to: Entity?) {
        if to != none {
            chased += 1
        }
    }

    event spooked()
",
    );
    edit(
        "scripts/magpie.pta",
        "brain.remember(@patina-magpie:friend, value: by)",
        "befriended_quietly()",
    );
    edit(
        "scripts/magpie.pta",
        "    event hid(kind: Item)",
        "    fn befriended_quietly() {}\n\n    event hid(kind: Item)",
    );
    edit(
        "scripts/magpie_log.pta",
        "        befriended += 1\n",
        "        befriended += 1
        brain.keep_awake = true
        brain.remember(@patina-magpie:flock, value: [entity, entity])
        brain.remember(@patina-magpie:fed, value: 2s)
        emit spooked()
",
    );
}

/// A world component for the tests alone, `Seasons`, whose function the steal's
/// considerations name with `world.` [H2]: the brain's hook runs on the magpie and
/// calls it on the world's carrier.
fn seasons(dir: &Path) {
    support::write(
        dir,
        "scripts/seasons.pta",
        "// For the tests alone: a world component a brain's consideration reads [H2].
component Seasons {
    sync var plenty = 1.0

    fn plenty_now() -> float {
        return plenty
    }
}
",
    );
    support::write(
        dir,
        "data/scope_components/world.ron",
        "ScopeComponents(
    id: \"patina-magpie:world\",
    scope: World,
    components: [\"patina-magpie:seasons\"],
)
",
    );
    let p = dir.join("data/brains/magpie.ron");
    let text = std::fs::read_to_string(&p).unwrap();
    let shininess = r#"(input: Script("shininess"), max: 1.0, curve: Preset("manifold:linear")),"#;
    let plenty = r#"(input: Script("world.Seasons.plenty_now"), max: 1.0, curve: Preset("manifold:linear")),"#;
    assert!(text.contains(shininess));
    let text = text.replacen(shininess, &format!("{shininess}\n             {plenty}"), 1);
    std::fs::write(&p, text).unwrap();
}

/// A world component's function as a consideration (H2, dec:2194): the steal is
/// weighed with it, the hook runs as the magpie's and calls the world's carrier, and
/// the nugget is carried with no hook falling back.
#[test]
fn a_world_components_function_weighs_a_steal() {
    support::home();
    let mut r = rig_with(seasons);
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(400, "the nugget is carried", |r| {
        r.carried(magpie) == Some(nugget)
    });
    let fell_back = r
        .trace(magpie)
        .into_iter()
        .filter(|(_, rec)| matches!(rec, TraceRecord::HookFallback { .. }))
        .count();
    assert_eq!(fell_back, 0, "every hook gave its value");
    r.no_problems();
}

#[test]
fn a_magpie_is_followed_along() {
    support::home();
    let mut r = rig_with(followed);
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(400, "the nugget is carried", |r| {
        r.carried(magpie) == Some(nugget)
    });
    let log = r.log(magpie);
    // hid, nuggets, befriended, took, chased.
    assert!(log[3] >= 1, "the steal's start heard: {log:?}");
    assert!(log[4] >= 1, "its target heard: {log:?}");
    assert_eq!(activity(&mut r.server, magpie).as_deref(), Some(STEAL));
    r.no_problems();
}

#[test]
fn a_gift_is_remembered_as_its_kinds_say() {
    support::home();
    let mut r = rig_with(followed);
    let (magpie, _nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    // Long enough that two seconds ago is a tick of this world's.
    r.step(120);
    r.hold("ada", ada, COIN, 1);
    // The world's tick, as a script reads it, and its rate.
    let clock = |r: &mut Rig| {
        r.server
            .with_world(|world| {
                (
                    manifold_server_state::teams::current_tick(world),
                    u64::from(manifold_engine::TickRate::of(world).hz),
                )
            })
            .unwrap()
    };
    let (before, rate) = clock(&mut r);
    r.give(ada, peer, magpie);
    assert_eq!(r.log(magpie)[2], 1, "`befriended` heard once");
    let key = support::durable(&mut r.server, magpie);
    // A list of entities: the magpie, twice.
    match r.memory(magpie, "patina-magpie:flock") {
        Some(MemoryValue::EntityList(l)) => {
            assert_eq!(l.iter().map(|e| e.id).collect::<Vec<_>>(), [key, key]);
        }
        other => panic!("a list of entities: {other:?}"),
    }
    // A tick: two seconds before the gift was heard, at the world's rate.
    match r.memory(magpie, "patina-magpie:fed") {
        Some(MemoryValue::Tick(t)) => {
            let (now, _) = clock(&mut r);
            assert!(
                t + 2 * rate >= before && t + 2 * rate <= now,
                "remembered 2 s ago: {t} (+{} within {before}..={now})",
                2 * rate
            );
        }
        other => panic!("a tick: {other:?}"),
    }
    // Pinned awake.
    let awake = r
        .server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ai::brain::Brain>(Entity::from_bits(magpie).unwrap().0)
                .map(|b| b.keep_awake)
                .unwrap_or(false)
        })
        .unwrap();
    assert!(awake, "`brain.keep_awake = true` pinned it awake");
    // `spooked` heard by the brain: its impulse fires, the only one this rig's
    // magpie has a cause for (the gift remembers no friend here).
    r.step(5);
    let impulses: Vec<u64> = r
        .trace(magpie)
        .into_iter()
        .filter(|(tick, rec)| {
            *tick >= before
                && matches!(
                    rec,
                    TraceRecord::SelectBegin {
                        reason: manifold_ai::api::trace::SelectReason::Impulse,
                        ..
                    }
                )
        })
        .map(|(tick, _)| tick)
        .collect();
    assert_eq!(impulses.len(), 1, "one impulse, `spooked`'s: {impulses:?}");
    r.no_problems();
}

/// creatures-1 items 7 to 9 (engine E1 to E3): a style, a tag memory, and a score
/// that asks another entity. Every player's body carries `Fan`, whose `bores`
/// computes only.
fn asks(dir: &Path) {
    let edit = |rel: &str, from: &str, to: &str| {
        let p = dir.join(rel);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains(from), "{rel} has `{from}`");
        std::fs::write(&p, text.replacen(from, to, 1)).unwrap();
    };
    support::write(
        dir,
        "data/styles/tame.ron",
        "Style(id: \"patina-magpie:tame\")\n",
    );
    support::write(
        dir,
        "data/tags/shiny.ron",
        "Tag(id: \"patina-magpie:shiny\")\n",
    );
    support::write(
        dir,
        "scripts/fan.pta",
        "// A player who may find magpies dull: the score asks.\ncomponent Fan {\n    let dull = false\n\n    pub fn bores() -> bool {\n        return dull\n    }\n}\n",
    );
    edit(
        "data/memories/magpie.ron",
        "    MemoryKind(id: \"patina-magpie:friend\", value: Entity, persist: true),\n",
        "    MemoryKind(id: \"patina-magpie:friend\", value: Entity, persist: true),\n    MemoryKind(id: \"patina-magpie:mark\", value: Tag),\n",
    );
    edit(
        "data/brains/magpie.ron",
        "\"manifold:last_hurt_by\"]",
        "\"manifold:last_hurt_by\", \"patina-magpie:mark\"]",
    );
    edit(
        "scripts/magpie.pta",
        "    fn shininess(drop: ItemDrop) -> float {\n",
        "    fn shininess(drop: ItemDrop) -> float {\n        if let p: Entity with Fan = drop.dropped_by {\n            if p.Fan.bores() { return 0.0 }   // on another entity: it only works things out\n        }\n",
    );
    edit(
        "scripts/magpie_log.pta",
        "    var befriended = 0\n",
        "    var befriended = 0
    var tamed = 0
    var marked = 0
    needs brain: Brain

    on every 0.25s {
        if brain.style == @patina-magpie:tame {
            tamed = 1
        }
        if brain.recall(@patina-magpie:mark) == @patina-magpie:tag/shiny {
            marked = 1
        }
    }
",
    );
    edit(
        "scripts/magpie_log.pta",
        "        befriended += 1\n",
        "        befriended += 1
        brain.style = @patina-magpie:tame
        brain.remember(@patina-magpie:mark, value: @patina-magpie:tag/shiny)
",
    );
}

#[test]
fn the_engine_asks_in_a_session() {
    support::home();
    let mut r = rig_with_parts(asks, &["patina-magpie:fan", "patina-magpie:fan--settings"]);
    let (magpie, nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    r.step(20);

    // Item 9: Ada finds magpies dull. The score asks her body's `Fan` (another
    // entity, in `read` mode): her nugget is weighed at 0 and left.
    support::set_setting(
        &mut r.server,
        ada,
        "patina-magpie:fan--settings",
        0,
        manifold_engine::dyn_value::DynScalar::Bool(true),
    );
    let hers = r.drop_at(NUGGET, 1, v(3.0, 3.0), Some(ada));
    r.step(200);
    let weighed = r.shininess_of(magpie, hers);
    assert!(!weighed.is_empty(), "the steal weighed Ada's nugget");
    assert!(
        weighed.iter().all(|i| *i == 0),
        "a dull dropper's drop scores 0: {weighed:?}"
    );
    assert_eq!(r.carried(magpie), None);

    // Items 7 and 8: a gift sets the style and remembers a tag, by their keys.
    r.hold("ada", ada, COIN, 1);
    r.give(ada, peer, magpie);
    assert_eq!(r.holds(nest, COIN), 1);
    let styled = r
        .server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ai::brain::Brain>(Entity::from_bits(magpie).unwrap().0)
                .map(|b| b.style.is_some())
                .unwrap_or(false)
        })
        .unwrap();
    assert!(
        styled,
        "`brain.style = @patina-magpie:tame` set the engine's style"
    );
    match r.memory(magpie, "patina-magpie:mark") {
        Some(MemoryValue::Tag(_)) => {}
        other => panic!("a tag: {other:?}"),
    }
    // A later run reads both back by their keys: hid, nuggets, befriended, tamed, marked.
    r.until(40, "the style and the tag read back", |r| {
        let log = r.log(magpie);
        log[3] == 1 && log[4] == 1
    });

    // Bob doesn't find magpies dull: his nugget is weighed and taken.
    let bob = r.join("bob");
    let bob_body = r.others[bob].body;
    let near = support::position(&mut r.server, magpie) - r.at;
    let his = r.drop_at(
        NUGGET,
        1,
        glam::Vec3::new(near.x + 1.0, 0.0, near.z),
        Some(bob_body),
    );
    r.until(400, "Bob's nugget is carried", |r| {
        r.carried(magpie) == Some(his)
    });
    assert!(r.shininess_of(magpie, his).contains(&ONE));
    r.no_problems();
}

// ---- Decision proofs, round 6 (r6/proofs-2) --------------------------------------

/// Replace the first `from` in `rel` of the mod at `dir` with `to`.
fn edit_file(dir: &Path, rel: &str, from: &str, to: &str) {
    let p = dir.join(rel);
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(from), "{rel} has `{from}`");
    std::fs::write(&p, text.replacen(from, to, 1)).unwrap();
}

/// The magpie's notices so far that contain `words`.
fn notices_with(r: &mut Rig, words: &str) -> Vec<String> {
    support::notices(&mut r.server)
        .into_iter()
        .filter(|n| n.contains(words))
        .collect()
}

/// [H1] A scripted brain stays deterministic: a steal recorded from the tick its nugget
/// lies there replays tick for tick, its score and its hide (a script's hooks) included,
/// in a fresh session from the recording's start.
#[test]
fn a_scripted_brain_replays_the_same() {
    support::home();
    let mut r = rig();
    r.step(2);
    // Recording from before anything is placed, so the replay places it too.
    r.server
        .replay_start("magpie-steal", Default::default(), false)
        .expect("recording starts");
    let (_magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the nugget is in the nest", |r| {
        r.holds(nest, NUGGET) == 1
    });
    r.step(5);
    let recording = r.server.replay_stop().expect("the recording");
    let outcome = r.server.replay_verify(recording);
    assert!(outcome.is_ok(), "every recorded tick verifies: {outcome:?}");
    r.no_problems();
}

/// [H3] A score out of fuel scores 0 and is flagged: `shininess` spinning past the
/// hook's fuel is traced `OutOfFuel`, weighs every drop 0 (the nugget is left), and
/// after its strikes its mod is told in words.
#[test]
fn a_score_out_of_fuel_scores_zero_and_is_flagged() {
    support::home();
    let mut r = rig_with(|dir| {
        edit_file(
            dir,
            "scripts/magpie.pta",
            "    fn shininess(drop: ItemDrop) -> float {\n",
            "    fn shininess(drop: ItemDrop) -> float {\n        var spin = 0\n        for _ in 0..10000000 { spin += 1 }\n        if spin < 0 { return 1.0 }\n",
        );
    });
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(600, "its score ran out of fuel", |r| {
        r.trace(magpie).iter().any(|(_, rec)| {
            matches!(
                rec,
                TraceRecord::HookFallback {
                    reason: HookFallbackReason::OutOfFuel,
                    ..
                }
            )
        })
    });
    r.until(600, "it is flagged", |r| {
        !notices_with(r, "in a row").is_empty()
    });
    let weighed = r.shininess_of(magpie, nugget);
    assert!(weighed.iter().all(|i| *i == 0), "scored 0: {weighed:?}");
    assert_eq!(r.carried(magpie), None, "the nugget is left");
    let flagged = notices_with(&mut r, "in a row");
    assert!(
        flagged.iter().any(|n| n.contains("shininess")),
        "{flagged:#?}"
    );
}

/// [H4] A task's `.failed` counts toward the thrash rule: a hide that fails `full`
/// again and again on its nugget blocks the steal of it (the trace's `Thrash`).
#[test]
fn a_tasks_failures_count_toward_the_thrash_rule() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 2.0));
    r.fill(nest, COIN, 1);
    let _nugget = r.drop_at(NUGGET, 1, v(5.0, 0.0), None);
    r.until(3_000, "the steal thrashes", |r| {
        r.trace(magpie)
            .iter()
            .any(|(_, rec)| matches!(rec, TraceRecord::Thrash { .. }))
    });
    let fails = r
        .trace(magpie)
        .iter()
        .filter(|(_, rec)| {
            matches!(
                rec,
                TraceRecord::Task {
                    event: TaskEvent::Failed(FailCode::Full),
                    ..
                }
            )
        })
        .count();
    assert!(fails >= 3, "three failed hides before the block: {fails}");
}

/// [H4, D13] A task's paused state is at most 16 KiB: a hide that waits holding a
/// 32 KiB string fails `other`, its `defer` lets the nugget go, and its mod is told in
/// words.
#[test]
fn a_task_paused_past_16_kib_fails_in_words() {
    support::home();
    let mut r = rig_with(|dir| {
        edit_file(
            dir,
            "scripts/magpie.pta",
            "        let loot = beak.held ?? return .failed\n",
            "        let loot = beak.held ?? return .failed\n        var pad = \"abcdefghabcdefgh\"\n        for _ in 0..11 { pad = \"{pad}{pad}\" }\n",
        );
        edit_file(
            dir,
            "scripts/magpie.pta",
            "        wait 0.6s\n",
            "        wait 0.6s\n        if pad.length == 0 { return .failed }\n",
        );
    });
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the hide fails `other`", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Failed(FailCode::Other))
    });
    r.step(2);
    assert_eq!(r.holds(nest, NUGGET), 0, "nothing hidden");
    let said = notices_with(&mut r, "16,384 bytes");
    assert!(
        said.iter().any(|n| n.contains("hide_treasure")),
        "{:#?}",
        support::notices(&mut r.server)
    );
}

/// [decided under the owner's delegation, 2026-11-16] A despawned creature's running
/// task stops at the engine's next flush point in the same tick, seeing the creature
/// as it was: the hide's `defer` lets the nugget go where the magpie stood.
#[test]
fn a_despawned_magpies_task_stops_and_lets_go_where_it_stood() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    r.until(1_200, "the hide waits", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Enter)
    });
    r.step(4);
    assert!(r.carried(magpie).is_some(), "it carries the nugget");
    let stood = support::position(&mut r.server, magpie);
    r.server
        .with_world(move |world| {
            world
                .despawn_with(
                    Entity::from_bits(magpie).unwrap(),
                    manifold_ecs::DespawnReason::Destroyed,
                    manifold_ecs::Cause::Console,
                )
                .expect("despawned");
            world.flush(manifold_ecs::Cause::Console);
        })
        .unwrap();
    r.step(3);
    assert!(!support::alive(&mut r.server, magpie), "the magpie is gone");
    let lies = r
        .drops()
        .into_iter()
        .find(|d| d.1 == NUGGET)
        .expect("the nugget is on the ground");
    assert!(
        lies.3.distance(stood) < 1.5,
        "where it stood: {} from {stood}",
        lies.3
    );
    assert_eq!(r.holds(nest, NUGGET), 0);
    r.no_problems();
}

/// [E24] While the steal carries the drop its own pick-up took, the steal's other
/// targets aren't candidates: the second nugget is weighed before and after the
/// carry, never during it.
#[test]
fn while_it_carries_one_the_steals_other_targets_are_no_candidates() {
    support::home();
    let mut r = rig();
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let first = r.drop_at(NUGGET, 1, v(6.0, 0.0), None);
    let second = r.drop_at(NUGGET, 1, v(6.0, -3.0), None);
    let tick = |r: &mut Rig| {
        r.server
            .with_world(|world| world.resource::<manifold_server_state::WorldTime>().tick)
            .unwrap()
    };
    r.until(1_200, "it carries a nugget", |r| {
        r.carried(magpie).is_some()
    });
    let carried = r.carried(magpie).unwrap();
    let other = if carried == first { second } else { first };
    let from = tick(&mut r);
    r.until(1_200, "it is in the nest", |r| r.holds(nest, NUGGET) == 1);
    let to = tick(&mut r);
    let key = support::durable(&mut r.server, other);
    let during: Vec<u64> = r
        .trace(magpie)
        .into_iter()
        .filter_map(|(t, rec)| match rec {
            TraceRecord::Candidate {
                activity: 0,
                target: Some(k),
                ..
            } if k == key && t > from && t < to => Some(t),
            _ => None,
        })
        .collect();
    assert!(
        during.is_empty(),
        "the other nugget was weighed while it carried: {during:?}"
    );
    // Once the first is hidden, the other is the steal's again.
    r.until(1_200, "the other is carried", |r| {
        r.carried(magpie) == Some(other)
    });
    r.no_problems();
}

/// [decided under the owner's delegation, 2026-11-16] `on given` that names its stack
/// lifts it from its slot inside the run, so a run that fails puts it back: the coin
/// stays in the crop, nothing reaches the nest, and the failure is told with its line.
#[test]
fn a_failed_gift_run_puts_the_lifted_stack_back() {
    support::home();
    let mut r = rig_with(|dir| {
        edit_file(
            dir,
            "scripts/magpie.pta",
            "        emit befriended(by)                // for other scripts: a quest, an achievement\n",
            "        emit befriended(by)                // for other scripts: a quest, an achievement\n        var bad = [1]\n        bad[5] = 2\n",
        );
    });
    let (magpie, nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    r.step(20);
    r.hold("ada", ada, COIN, 1);
    r.give(ada, peer, magpie);
    r.step(2);
    assert_eq!(r.holds(nest, COIN), 0, "nothing reached the nest");
    assert_eq!(r.holds(magpie, COIN), 1, "the coin is back in the crop");
    assert_eq!(r.log(magpie)[2], 0, "`befriended` undone with the run");
    assert!(r.memory(magpie, FRIEND).is_none(), "nothing remembered");
    let script =
        std::fs::read_to_string(r.tmp.path().join(MAGPIE).join("scripts/magpie.pta")).unwrap();
    let line = support::line_of(&script, "bad[5] = 2");
    let problems = support::problems(&mut r.server);
    assert!(
        problems
            .iter()
            .any(|p| p.notice().contains(&format!(":{line}"))),
        "{:#?}",
        support::notices(&mut r.server)
    );
}

/// [creatures-1] A tag memory is kept by the tag's key in a save: remembered at a gift,
/// it is the same tag after a restart, which a run reads back by its key.
#[test]
fn a_tag_memory_keeps_its_key_across_a_restart() {
    support::home();
    let mut r = rig_with_parts(
        |dir| {
            asks(dir);
            edit_file(
                dir,
                "data/memories/magpie.ron",
                "MemoryKind(id: \"patina-magpie:mark\", value: Tag)",
                "MemoryKind(id: \"patina-magpie:mark\", value: Tag, persist: true)",
            );
            edit_file(
                dir,
                "scripts/magpie_log.pta",
                "            marked = 1\n",
                "            marked += 1\n",
            );
        },
        &["patina-magpie:fan", "patina-magpie:fan--settings"],
    );
    let (magpie, _nest) = r.place(v(2.0, 0.0), v(2.0, 6.0));
    let (ada, peer) = (r.ada.body, r.ada.peer);
    r.step(20);
    r.hold("ada", ada, COIN, 1);
    r.give(ada, peer, magpie);
    r.until(40, "the tag reads back", |r| r.log(magpie)[4] >= 1);
    let key = support::durable(&mut r.server, magpie);
    let Rig {
        session,
        server,
        ada,
        tmp,
        ..
    } = r;
    drop(ada);
    server.shutdown().unwrap();
    let (server, ada, at) = serve(tmp.path());
    let mut r = Rig {
        session,
        server,
        ada,
        others: Vec::new(),
        at,
        tmp,
    };
    let magpie = found(&mut r.server, key).expect("the magpie is back");
    match r.memory(magpie, "patina-magpie:mark") {
        Some(MemoryValue::Tag(_)) => {}
        other => panic!("the tag, kept: {other:?}"),
    }
    let before = r.log(magpie)[4];
    r.until(40, "the tag reads back by its key", |r| {
        r.log(magpie)[4] > before
    });
    r.no_problems();
}

/// [H2, X4] A hook another mod's brain names (`Script("patina-magpie-taste:keen")`) is
/// that mod's `pub fn`, and runs as its own mod, on the component it belongs to: the
/// taste mod finds any drop a treasure, so the magpie steals the pebble it would leave.
#[test]
fn a_hook_another_mod_offers_runs_as_its_own_mod() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let taste = tmp.path().join("patina-magpie-taste");
    support::write(
        &taste,
        "mod.toml",
        "[package]\nid = \"patina-magpie-taste\"\nname = \"patina-magpie-taste\"\n\
         display_name = \"Patina Magpie Taste\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\n\
         side = \"both\"\nkind = \"game-module\"\nwasm = \"patina_magpie_taste.component.wasm\"\n\
         data_format = 1\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    support::write(
        &taste,
        "scripts/taste.pta",
        "// Another mod's taste, which the magpie's brain names: every drop a treasure.\n\
         pub component Taste {\n    let liking = 1.0\n\n    pub fn keen(drop: ItemDrop) -> float {\n        return liking\n    }\n}\n",
    );
    Session::open(&taste, &[])
        .build()
        .unwrap_or_else(|e| panic!("the taste mod compiles: {e:#?}"));
    let dir = tmp.path().join(MAGPIE);
    copy_sources(MAGPIE, &dir);
    model(&dir);
    edit_file(
        &dir,
        "mod.toml",
        "[deps]\n",
        "[deps]\npatina-magpie-taste = \"^0.1\"\n",
    );
    edit_file(
        &dir,
        "data/brains/magpie.ron",
        "Script(\"shininess\")",
        "Script(\"patina-magpie-taste:keen\")",
    );
    edit_file(
        &dir,
        "data/archetypes/magpie.ron",
        "        \"patina-magpie:magpie_log\": (),\n",
        "        \"patina-magpie:magpie_log\": (),\n        \"patina-magpie-taste:taste\": (),\n        \"patina-magpie-taste:taste--settings\": (),\n",
    );
    let mut with = base();
    with.push(taste.clone());
    let mut session = Session::open(&dir, &with);
    session
        .build()
        .unwrap_or_else(|e| panic!("the magpie compiles: {e:#?}"));
    pack(&tmp.path().join(PACK), &[]);
    let (server, ada, at) = serve_with(tmp.path(), &[taste]);
    let mut r = Rig {
        session,
        server,
        ada,
        others: Vec::new(),
        at,
        tmp,
    };
    let (magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let pebble = r.drop_at(PEBBLE, 1, v(7.0, 0.0), None);
    r.until(1_200, "the pebble is carried", |r| {
        r.carried(magpie) == Some(pebble)
    });
    assert!(
        r.shininess_of(magpie, pebble).contains(&ONE),
        "the other mod's hook weighed it 1"
    );
    r.no_problems();
}

/// The default world's carrier: the entity carrying the mod's world components.
fn world_carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<(
                    &manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>,
                    &manifold_engine::InWorldSpace,
                )>()
                .iter()
                .find(|(_, (c, space))| {
                    c.get().0 == manifold_engine::scope_carrier::Scope::World
                        && space.0 == manifold_world::WorldSpaceId::DEFAULT
                })
                .map(|(e, _)| Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default world has a carrier")
}

/// Despawn `magpie` as the console does, mid-hide (its task waiting with the nugget
/// in its beak): where it stood.
fn despawn_mid_hide(r: &mut Rig, magpie: u64) -> glam::Vec3 {
    r.until(1_200, "the hide waits", |r| {
        r.hide_event(magpie, |e| *e == TaskEvent::Enter)
    });
    r.step(4);
    assert!(r.carried(magpie).is_some(), "it carries the nugget");
    let stood = support::position(&mut r.server, magpie);
    r.server
        .with_world(move |world| {
            world
                .despawn_with(
                    Entity::from_bits(magpie).unwrap(),
                    manifold_ecs::DespawnReason::Destroyed,
                    manifold_ecs::Cause::Console,
                )
                .expect("despawned");
            world.flush(manifold_ecs::Cause::Console);
        })
        .unwrap();
    r.step(3);
    assert!(!support::alive(&mut r.server, magpie), "the magpie is gone");
    stood
}

/// [decided under the owner's delegation, 2026-11-16] A despawned creature's task
/// stop sees the creature as it was, and its writes to the gone creature are
/// dropped while its writes to others apply: the hide's `defer` counts on the
/// magpie's own var and on a world component, and lets the nugget go. Nothing
/// fails; the world's count is there; the nugget lies where the magpie stood.
#[test]
fn a_despawned_magpies_stop_drops_its_own_writes_and_others_apply() {
    support::home();
    let mut r = rig_with(|dir| {
        let path = dir.join("scripts/magpie.pta");
        let text = std::fs::read_to_string(&path).unwrap();
        let text = text
            .replace(
                "    let liked: [Item] = [@base:copper_coin, @base:diamond, @base:glass_bead]\n",
                "    let liked: [Item] = [@base:copper_coin, @base:diamond, @base:glass_bead]\n    var stops = 0\n",
            )
            .replace(
                "defer { beak.drop_here() }",
                "defer {\n            stops = stops + 1\n            world.Tally.count()\n            beak.drop_here()\n        }",
            );
        assert!(text.contains("world.Tally.count()") && text.contains("var stops"));
        std::fs::write(&path, text).unwrap();
        support::write(
            dir,
            "scripts/tally.pta",
            "// Test-only: a world component the hide's stop counts on.\ncomponent Tally {\n    var stops = 0\n\n    pub fn count() {\n        stops = stops + 1\n    }\n}\n",
        );
        support::write(
            dir,
            "data/scope_components/world.ron",
            "ScopeComponents(\n    id: \"patina-magpie:world\",\n    scope: World,\n    components: [\"patina-magpie:tally\"],\n)\n",
        );
    });
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    let carrier = world_carrier(&mut r.server);
    assert_eq!(
        support::ints(&support::part(
            &mut r.server,
            carrier,
            "patina-magpie:tally"
        )),
        [0]
    );
    let stood = despawn_mid_hide(&mut r, magpie);
    r.no_problems();
    assert_eq!(
        support::ints(&support::part(
            &mut r.server,
            carrier,
            "patina-magpie:tally"
        )),
        [1],
        "the stop's write to the world applied"
    );
    let lies = r
        .drops()
        .into_iter()
        .find(|d| d.1 == NUGGET)
        .expect("the nugget is on the ground");
    assert!(
        lies.3.distance(stood) < 1.5,
        "where it stood: {} from {stood}",
        lies.3
    );
    assert_eq!(r.holds(nest, NUGGET), 0);
    assert!(
        !support::alive(&mut r.server, magpie),
        "nothing brought it back"
    );
}

/// [decided under the owner's delegation, 2026-11-16] A despawned creature's stop
/// that places what it carried on the ground where no chunk is loaded is refused
/// (the run fails at the call, so it is undone), and what the creature carried
/// stays carried: the nugget still exists, once, where it was, never in the nest.
#[test]
fn a_despawned_magpies_placement_where_no_chunk_is_loaded_is_refused() {
    support::home();
    let mut line = 0;
    let mut r = rig_with(|dir| {
        let path = dir.join("scripts/magpie.pta");
        let text = std::fs::read_to_string(&path).unwrap().replace(
            "defer { beak.drop_here() }",
            "defer {\n            if beak.held != none {\n                world.drop(beak.take(), at: BlockPos(x: 4000, y: 0, z: 4000))\n            }\n        }",
        );
        assert!(text.contains("world.drop"));
        line = support::line_of(&text, "world.drop(");
        std::fs::write(&path, text).unwrap();
        // A ground placement is an item give (the crops' world.drop is too).
        let toml = dir.join("mod.toml");
        let text = std::fs::read_to_string(&toml).unwrap().replace(
            "uses = [\"item.edit\",",
            "uses = [\"item.give\", \"item.edit\",",
        );
        std::fs::write(&toml, text).unwrap();
    });
    let (magpie, nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let nugget = r.drop_at(NUGGET, 1, v(7.0, 0.0), None);
    let stood = despawn_mid_hide(&mut r, magpie);
    r.step(20);
    let problems = support::notices(&mut r.server);
    eprintln!("{problems:#?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains(&format!("magpie.pta:{line}"))),
        "the stop's run failed at the placement (line {line}): {problems:#?}"
    );
    let nuggets: Vec<_> = r.drops().into_iter().filter(|d| d.1 == NUGGET).collect();
    assert_eq!(nuggets.len(), 1, "the nugget exists once: {nuggets:?}");
    assert_eq!(nuggets[0].0, nugget, "the drop it carried, kept");
    assert!(
        nuggets[0].3.distance(stood) < 2.5,
        "where it was when its carrier left: {} from {stood}",
        nuggets[0].3
    );
    assert_eq!(r.holds(nest, NUGGET), 0);
}

/// [H7] The profiler shows each hook's cost, per hook: a player watching the mod's
/// scripts (`/scripts watch on`, which subscribes the debug stream's `Scripts`
/// domain, the data of any cost column or profiler) is sent cost frames whose hook
/// rows name `shininess` by its module and hook, with its calls and work units.
#[test]
fn the_profiler_shows_each_hooks_cost() {
    use manifold_net_protocol::protocol::debug::{DebugDomain, decode_payload};
    use manifold_net_protocol::protocol::script_feed::ScriptsCostFrame;
    support::home();
    let mut r = rig();
    let peer = r.ada.peer;
    r.server
        .with_world(move |w| {
            w.resource_mut::<manifold_server_state::ConnectionPermission>()
                .set_overrides(peer, vec!["dev.scripts".into()], Vec::new())
        })
        .unwrap();
    r.step(2);
    r.ada
        .client
        .send_console(&format!("/scripts watch on {MAGPIE}"));
    r.step(5);
    eprintln!("console: {:?}", r.ada.client.console());
    let (_magpie, _nest) = r.place(v(4.0, 0.0), v(4.0, 8.0));
    let _pebble = r.drop_at(PEBBLE, 1, v(7.0, 0.0), None);
    let mut rows = Vec::new();
    for _ in 0..60 {
        r.step(10);
        rows = r
            .ada
            .client
            .debug_frames()
            .iter()
            .filter(|(d, _)| *d == DebugDomain::Scripts)
            .filter_map(|(_, p)| decode_payload::<ScriptsCostFrame>(p))
            .flat_map(|f| f.hooks)
            .filter(|h| h.hook.contains("shininess"))
            .collect::<Vec<_>>();
        if !rows.is_empty() {
            break;
        }
    }
    let frames = r
        .ada
        .client
        .debug_frames()
        .iter()
        .filter(|(d, _)| *d == DebugDomain::Scripts)
        .count();
    eprintln!("{frames} cost frames; shininess rows: {rows:#?}");
    assert!(frames > 0, "the watcher is sent cost frames");
    assert!(!rows.is_empty(), "a frame's hook rows name shininess");
    for row in &rows {
        assert_eq!(row.module.as_str(), MAGPIE, "{row:?}");
        assert!(row.calls >= 1, "its calls: {row:?}");
        assert!(row.units >= 2 * row.calls, "its work units: {row:?}");
    }
    r.no_problems();
}
