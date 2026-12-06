//! Rung 11 end to end: the nightbloom of `examples/scripts/06-crops`, a block with
//! a timer, a use and a catch-up, as the example writes it
//! (`tests/mods/patina-crops`, with the mod's own keys and a `grow_time` of a
//! second in its definition so a test sees it grow).
//!
//! - `a_bloom_grows_at_night_near_water`: at night a bloom near water rises
//!   stage by stage, never past 4; one far from water stays where it is.
//! - `a_bloom_stands_still_by_day`: by day nothing grows, near water or not.
//! - `a_grown_bloom_spreads_onto_grass`: at 4, new blooms appear only on empty
//!   cells above grass.
//! - `a_spread_into_a_claim_is_left_alone`: with a protection over every cell it
//!   could spread to, the engine refuses each `set_block` as `.protected`, the
//!   script's `?? return` takes it, and nothing changes or is said.
//! - `picking_a_grown_bloom_gives_petals`: a use at stage 4 gives 2 to 4 petals,
//!   minted as "nightbloom picked", and sets stage 1; below 4 a use changes
//!   nothing. Nothing is made or lost: the petals minted are the petals in the bag.
//! - `petals_overflow_at_the_feet`: with the bag full, a pick's petals land at the
//!   player's feet (E5), and all of them are still somewhere.
//! - `a_pick_and_a_growth_in_one_tick`: a use and a timer run write one cell in
//!   one tick (E18): both apply, and neither is refused as busy.
//! - `a_bloom_catches_up`: the server off for ten seconds, with the world's
//!   `manifold:offline-credit` set: when its chunk comes back the bloom has
//!   caught up, `min(stage + missed div 2, 4)`. (Stage 0's other route, the
//!   player going far off, needs the chunk saved before it may leave, and the
//!   harness saves once an hour.)
//! - `a_restart_keeps_the_blooms`: stages are kept by a save and a restart, and
//!   the timer carries on after it.
//! - `a_live_edit_reaches_the_next_run`: a body edit applies at the next run; an
//!   interval edit is said to need a restart (P0970), since the engine takes a
//!   block's timers when the mod loads (E10, on the engine's later list).
//! - `a_watcher_hears_its_placement_neighbours_and_break` (blocks-1): a block's
//!   `on placed`, `on neighbour_changed` (reading the neighbour as a nightbloom,
//!   `world.block_at(p, as:)`) and `on broken` (a petal minted and dropped where it
//!   stood, `world.drop`), through the engine's block events.
//! - `a_failing_cell_is_undone_alone` (blocks-1, the engine's D06): of two cells
//!   of a timer that runs every tick, so they come in one record, the one on water
//!   fails each tick and the other counts on; the failure is said once.
//! - `a_states_light_follows_the_property_its_script_changes`,
//!   `a_states_looks_follow_the_property_its_script_changes` and
//!   `a_break_rolls_the_states_loot_table` (blocks E6): the test-only glowcap's use
//!   grows it a stage (`block.stage += 1`), and its definition's `states` and its
//!   model's parts give each stage its light (stage 2 glows), its look (a spore's
//!   whole model at 0, the cap a part drawn only at 2) and its loot (a grown one's
//!   break rolls its table). `a_scripts_break_rolls_the_states_loot_table` breaks it
//!   through its script's `world.break_block` (the engine's fix, bulk-15).
//! - `a_timer_in_ticks_runs_every_so_many_ticks` (blocks-1b, E4): the test-only
//!   tally's `on every 2t` runs about every second tick.
//! - `a_world_check_stops_a_types_cells_at_night` (the engine note of B4): the
//!   test-only sprig's code opens with `if world.clock.is_night { return }`, a check
//!   of the world the compiled code asks once for a record's world: by day two sprigs
//!   count on, at night neither does, and by day again both go on.
//! - `a_world_check_holds_the_types_timer_while_it_returns` (block-timer guards,
//!   owner 2026-12-05): where the sprig's check returns, the engine holds its timer
//!   in that world (`pause-in`) and runs it no more there; when it would have run,
//!   the mod asks the check again, and by day lets it go (`resume-in`).
//! - `a_paused_game_holds_block_timers` (Time and waiting): `/time freeze` holds a
//!   block's `on every`: a sprig counts on by day, stands while the game is paused,
//!   and counts on after the resume.
//! - `a_broken_pinata_drops_its_loot_tables_stacks` (blocks-1b, E2): the test-only
//!   piñata's `on broken` rolls its loot table (`Loot.roll`) and drops the stack it
//!   gives, minted under the table.
//! - `a_kept_roll_hands_on_each_of_its_stacks` (B7): the test-only hoard's use keeps
//!   its loot table's roll in a local list (`let drops = Loot.roll(…)`), gives the
//!   first stack, taken out with `remove(at:)`, to the player, and hands the list to
//!   a function that drops the rest where it stands; the run balances.
//! - `a_needed_component_is_kept_on_the_cell` (blocks-1b, E3b): the test-only
//!   keeper's `needs counter: Counter` is a record on its cell, which its timer's runs
//!   count on in turn, and which goes with the block when it breaks.
//! - `a_cell_component_holding_items_is_kept_out_of_undo` (B3, the undo choice): the
//!   keeper's record comes back with an editor's revert (`undo: Include`); the jar's,
//!   which keeps coins and stacks, does not (`undo: Exclude`).
//! - `a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest` (B3): the test-only
//!   jar keeps coins and two stacks of petals (one and two) in the engine's item cells
//!   on its cell, the map's entries in its record (a use fills it). The player breaks
//!   it: its `on broken` reads its map as it was when it broke, takes the stack of one
//!   into the player's bag and four of the coins into their purse, and the engine
//!   drops the rest where it stood, the stack of two on the ground and the coins to
//!   lost-and-found. Nothing is made or lost.
//! - `a_broken_chest_gives_its_first_slot_and_spills_the_rest` (B3): the test-only
//!   chest's cell holds the container its definition names. A use puts two stacks
//!   into it from code (three petals, two dew). The player breaks it: the engine holds
//!   its stacks for its `on broken`, which takes the first slot's into the player's
//!   bag, and spills the rest (the dew) on the ground where it stood once that ran.
//!   Nothing is made or lost.
//! - `a_fill_is_waited_for_and_gives_its_count` (world-fill): the test-only mason's
//!   `wait world.fill` fills the box above it with grass over ticks, and its task
//!   wakes with the count changed.
//! - `a_refused_fill_fails_its_wait` (world-fill): a claim over the box refuses the
//!   fill, its wait fails `refused`, and nothing is written.
//! - `a_setting_changed_in_data_reaches_the_built_script`: the block's definition
//!   edited, its `petal` another item kind, and the mod not built again: after a
//!   restart a pick gives that kind. A block's settings are its kind's, read when it
//!   runs, not built into its code [B1]. (Live, without the restart, waits on the
//!   harness: its session declares no block sources, so it applies no live block
//!   edit.)
//!
//! A use is queued as the engine's use of a usable block queues one
//! (`block_events::queue_use`); the time of day is set on the world's clock. The
//! headless session's world has no sky, so no night (`sun-of` says no day, and a
//! bloom never grows, as the language says of such a world): the rig gives it the
//! engine's test planet first.

mod support;

use std::path::Path;
use std::sync::Arc;

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use manifold_world::{BlockPos, BlockRegistry, WorldSpaceId};
use support::{Session, copy_sources, player_pack, reload};

const CROPS: &str = "patina-crops";
const PACK: &str = "patina-e2e-crops";
const BLOOM: &str = "patina-crops:nightbloom";
const WATER: &str = "patina-crops:water";
const GRASS: &str = "patina-crops:grass";
const GLOWCAP: &str = "patina-crops:glowcap";
const TICKER: &str = "patina-crops:ticker";
const WATCHER: &str = "patina-crops:watcher";
const BREAKER: &str = "patina-crops:breaker";
const TALLY: &str = "patina-crops:tally";
const SPRIG: &str = "patina-crops:sprig";
const PINATA: &str = "patina-crops:pinata";
const KEEPER: &str = "patina-crops:keeper";
const HOARD: &str = "patina-crops:hoard";
const JAR: &str = "patina-crops:jar";
const CHEST: &str = "patina-crops:chest";
const COINS: &str = "patina-crops:coins";
const MASON: &str = "patina-crops:mason";
const PETAL: &str = "patina-crops:night_petal";
const DEW: &str = "patina-crops:dew";
/// The player's bag: one slot, which any mod may put into (a pick's `receive`).
const POUCH: &str = "patina-e2e-crops:pouch";
const POUCH_LAYOUT: &str = r#"[
    ContainerLayout(
        id: "patina-e2e-crops:pouch",
        hosts: [Entity],
        audience: Owner,
        acl: Entries([
            (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
            (principal: Anyone, allow: [Deposit]),
        ]),
        sections: [
            Section(name: "pouch", topology: List(1)),
        ],
        aliases: {},
    ),
]
"#;
/// The ground a `receive` spills onto (E5): the world's drop archetype, as a
/// game's content names one (the base library's is not in the engine repo).
const DROP: &str = r#"Archetype(id: "patina-e2e-crops:item_drop", persistence: Saved,
    spatial_layers: ["patina-e2e-crops:item"], bounds_radius: 0.25,
    components: { "manifold-sim:position": () })
"#;
const DROP_LAYER: &str = "SpatialLayer(id: \"patina-e2e-crops:item\")\n";
const DROP_CONFIG: &str = r#"[ Patch(target: "manifold:config", ops: [
    Set(path: ["drop_archetype"], value: Some("patina-e2e-crops:item_drop")),
]) ]
"#;
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

struct Rig {
    crops: Session,
    server: Server,
    presser: Presser,
    /// The player's connection, their body and its lasting id.
    peer: u64,
    body: (u64, u64),
    /// Where they stand.
    at: glam::Vec3,
    tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(CROPS);
    copy_sources(CROPS, &dir);
    let mut crops = Session::open(&dir, &[]);
    let built = crops
        .build()
        .unwrap_or_else(|e| panic!("the crops compile: {e:#?}"));
    eprintln!(
        "a full build of patina-crops took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );
    // The timers as the engine was told them.
    let shapes = std::fs::read_to_string(dir.join(".patina/shapes.txt")).unwrap_or_default();
    for line in shapes.lines().filter(|l| l.starts_with("timer ")) {
        eprintln!("declared: {line}");
    }
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &[
            format!("\"manifold-item:container\": (layout: \"{POUCH}\")").as_str(),
            // The jar's break pays into it (`scripts/jar.pta`, B3).
            "patina-crops:purse",
        ],
        true,
    );
    support::write(&pack, "data/container_layouts/pouch.ron", POUCH_LAYOUT);
    support::write(&pack, "data/archetypes/item_drop.ron", DROP);
    support::write(&pack, "data/spatial-layers/item.ron", DROP_LAYER);
    support::write(&pack, "data/gameplay/config.update.ron", DROP_CONFIG);
    let (server, presser, peer, body, at) = serve(tmp.path());
    Rig {
        crops,
        server,
        presser,
        peer,
        body,
        at,
        tmp,
    }
}

/// Serve the mod built under `tmp`, its world saved under it too, and join a
/// player, in a world with days and nights: the server, the player, their
/// connection, body and lasting id, and where they stand.
fn serve(tmp: &Path) -> (Server, Presser, u64, (u64, u64), glam::Vec3) {
    let booted = ModTest::at(tmp.join(CROPS))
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
            "Picker",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let peer = presser.player_id().expect("joined");
    support::watch(&mut server, &mut presser, &mut []);
    presser.take_cues();
    // A sky, so the world has days and nights.
    server
        .with_world(|world| {
            use manifold_engine::world::WorldSun;
            world.insert_resource(manifold_engine::sky::fixture::planet());
            if !world.contains_resource::<manifold_engine::sim::TimeScale>() {
                world.insert_resource(manifold_engine::sim::TimeScale::default());
            }
            if !world.contains_resource::<WorldSun>() {
                world.insert_resource(WorldSun::default());
            }
        })
        .unwrap();
    let body = support::body_of(&mut server, peer).expect("the player's body");
    let id = support::durable(&mut server, body);
    let at = support::position(&mut server, body);
    (server, presser, peer, (body, id), at)
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], ticks)
            .unwrap();
    }

    /// Save the world, stop the server and start it again on the save.
    fn restart(self) -> Rig {
        self.restart_after(std::time::Duration::ZERO)
    }

    /// [`Self::restart`], the server off for `off`.
    fn restart_after(self, off: std::time::Duration) -> Rig {
        let Rig {
            crops,
            server,
            presser,
            tmp,
            ..
        } = self;
        drop(presser);
        server.shutdown().unwrap();
        std::thread::sleep(off);
        let (server, presser, peer, body, at) = serve(tmp.path());
        Rig {
            crops,
            server,
            presser,
            peer,
            body,
            at,
            tmp,
        }
    }

    /// The cell `dx` blocks along x and `dz` along z from the player's feet.
    fn cell_at(&self, dx: i32, dz: i32) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + dx,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32 + dz,
        ]
    }

    /// The cell `dx` blocks along x from the player's feet.
    fn cell(&self, dx: i32) -> [i32; 3] {
        self.cell_at(dx, 0)
    }

    fn put(&mut self, pos: [i32; 3], name: &str) {
        self.server.set_block(pos, name).unwrap();
        self.step(2);
        assert_eq!(self.server.block_at(pos).unwrap().as_deref(), Some(name));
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

    /// The value the cell at `pos` holds, and what the engine's registry gives it:
    /// `f(registry, value)` [blocks E6].
    fn value_of<T: Send + 'static>(
        &mut self,
        pos: [i32; 3],
        f: impl FnOnce(&BlockRegistry, manifold_world::BlockId) -> T + Send + 'static,
    ) -> T {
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
                )
                .expect("a block there");
                f(&registry, value)
            })
            .unwrap()
    }

    /// The light the cell at `pos` gives: its value's emission, a level per colour
    /// channel (0 to 15) [blocks E6.3].
    fn light(&mut self, pos: [i32; 3]) -> [u8; 3] {
        self.value_of(pos, |registry, value| {
            registry.get(value).expect("a known value").light_emission
        })
    }

    /// The textures of the model the cell at `pos` draws, its value's, in order
    /// [blocks E6.1].
    fn looks(&mut self, pos: [i32; 3]) -> Vec<String> {
        self.value_of(pos, |registry, value| {
            registry
                .cooked_model(value)
                .expect("a model")
                .textures
                .clone()
        })
    }

    /// The engine breaks the cell at `pos` as a hit's break does, outside a use
    /// (`submit_cell_break`, as an engine rule), its yield dropping [blocks E6.2].
    fn break_cell(&mut self, pos: [i32; 3]) {
        let submitted = self
            .server
            .with_world(move |world| {
                use manifold_server_state::items::use_::{CellBreaker, submit_cell_break};
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let now =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                let by = CellBreaker::Rule("patina-e2e");
                submit_cell_break(world, by, WorldSpaceId::DEFAULT, at, now, true)
            })
            .unwrap();
        assert!(submitted, "the break was submitted");
        self.step(4);
        assert_eq!(
            self.server.block_at(pos).unwrap().as_deref(),
            Some("manifold:air"),
            "broken"
        );
    }

    /// The player breaks the cell at `pos` (`submit_cell_break` as them, as a hit's
    /// break is), its yield dropping [B3].
    fn break_as_player(&mut self, pos: [i32; 3]) {
        let peer = self.peer;
        let submitted = self
            .server
            .with_world(move |world| {
                use manifold_server_state::items::use_::{CellBreaker, submit_cell_break};
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let now =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                let uuid = world
                    .resource::<manifold_server_state::items::ItemConnections>()
                    .conns
                    .get(&peer)
                    .expect("the player's item session")
                    .uuid;
                let by = CellBreaker::Player { peer, uuid };
                submit_cell_break(world, by, WorldSpaceId::DEFAULT, at, now, true)
            })
            .unwrap();
        assert!(submitted, "the break was submitted");
        self.step(4);
        assert_eq!(
            self.server.block_at(pos).unwrap().as_deref(),
            Some("manifold:air"),
            "broken"
        );
    }

    /// The player uses the glowcap at `pos`, and the run is let happen.
    fn grow_glowcap(&mut self, pos: [i32; 3]) {
        self.use_block(pos);
        self.step(4);
    }

    fn stage(&mut self, pos: [i32; 3]) -> i64 {
        let text = self.prop(pos, "stage").expect("a bloom");
        text.parse().unwrap()
    }

    /// Step a second at a time until the bloom at `pos` is at stage 4, at most a
    /// minute.
    fn grow(&mut self, pos: [i32; 3]) {
        let rate = support::tick_rate(&mut self.server);
        for _ in 0..60 {
            if self.stage(pos) == 4 {
                return;
            }
            self.step(rate);
        }
        assert_eq!(self.stage(pos), 4, "fully grown");
    }

    /// Midnight (0) or noon (0.5), on the world's clock; whether the sun then says
    /// it is night.
    fn time_of_day(&mut self, fraction: f64) -> bool {
        self.server
            .with_world(move |world| {
                let clock = world.resource_mut::<manifold_engine::world::WorldClock>();
                clock.days_since_epoch = clock.days_since_epoch.floor() + fraction;
            })
            .unwrap();
        self.step(2);
        self.server
            .with_world(|world| {
                let sun =
                    manifold_server_state::world_clock::sun_state(world, WorldSpaceId::DEFAULT);
                sun.phase == manifold_engine::world::DayPhase::Night
            })
            .unwrap()
    }

    /// The player uses the block at `pos`, as the engine queues a use.
    fn use_block(&mut self, pos: [i32; 3]) {
        let (peer, body) = (self.peer, self.body);
        let heard = self
            .server
            .with_world(move |world| {
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let value =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                manifold_server_state::block_events::queue_use(
                    world,
                    WorldSpaceId::DEFAULT,
                    at,
                    value,
                    body,
                    peer,
                )
            })
            .unwrap();
        assert!(heard, "a handler hears the use");
    }

    /// How many petals the player's bag holds.
    fn petals(&mut self) -> u64 {
        self.held(PETAL)
    }

    /// How many items of `kind` the player's bag holds.
    fn held(&mut self, kind: &'static str) -> u64 {
        let body = self.body.0;
        self.server
            .with_world(move |world| {
                manifold_server_state::items::query::count_on(
                    world,
                    Entity::from_bits(body).unwrap(),
                    kind,
                    &manifold_item::ops::SectionSel::All,
                )
            })
            .unwrap()
            .unwrap_or(0)
    }

    /// The bloom's setting `name` as the engine holds its definition, RON text.
    fn setting(&mut self, name: &'static str) -> Option<String> {
        self.server
            .with_world(move |world| {
                let registry = {
                    let resources = world.resources_ref();
                    Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
                };
                let id = registry.lookup_by_name(BLOOM)?;
                registry
                    .authored(id)?
                    .settings
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v.clone())
            })
            .unwrap()
    }

    /// Every entry of the item ledger not yet written to the store, as text.
    fn ledger(&mut self) -> Vec<String> {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_server_state::items::ItemLedger>()
                    .entries()
                    .map(|e| format!("{:?}", e.body))
                    .collect()
            })
            .unwrap()
    }

    /// The item ledger's mints not yet written to the store: each one's kind, its
    /// count, and its reason as the ledger says it.
    fn minted(&mut self) -> Vec<(String, u64, String)> {
        self.server
            .with_world(|world| {
                let ledger = world.resource::<manifold_server_state::items::ItemLedger>();
                ledger
                    .entries()
                    .filter_map(|e| match &e.body {
                        manifold_item::ledger::LedgerBody::Mint { item, source, .. } => {
                            Some((item.kind.to_string(), item.count, format!("{source:?}")))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap()
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

#[test]
fn a_bloom_grows_at_night_near_water() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water, dry) = (r.cell(1), r.cell(3), r.cell(12));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    r.put(dry, BLOOM);
    let rate = support::tick_rate(&mut r.server);
    let mut seen = vec![r.stage(bloom)];
    for _ in 0..20 {
        r.step(rate);
        seen.push(r.stage(bloom));
    }
    assert!(
        seen.windows(2).all(|w| w[0] <= w[1]),
        "it only rises: {seen:?}"
    );
    assert!(*seen.last().unwrap() >= 1, "it grew: {seen:?}");
    assert!(seen.iter().all(|s| *s <= 4), "never past 4: {seen:?}");
    assert_eq!(r.stage(dry), 0, "far from water, it stands still");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_bloom_stands_still_by_day() {
    let mut r = rig();
    assert!(!r.time_of_day(0.5), "noon is day");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    let rate = support::tick_rate(&mut r.server);
    r.step(10 * rate);
    assert_eq!(r.stage(bloom), 0, "by day nothing grows");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_grown_bloom_spreads_onto_grass() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell_at(1, 0), r.cell_at(1, -3));
    // Grass under the cells beside the bloom on one side of it (z 0 to 2); the
    // floor everywhere else.
    for dx in -1..=3 {
        for dz in 0..=2 {
            let [x, y, z] = r.cell_at(dx, dz);
            r.server.set_block([x, y - 1, z], GRASS).unwrap();
        }
    }
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    r.grow(bloom);
    let rate = support::tick_rate(&mut r.server);
    let mut blooms = Vec::new();
    for _ in 0..40 {
        r.step(rate);
        blooms.clear();
        for dx in -5..=7 {
            for dz in -6..=6 {
                let pos = r.cell_at(dx, dz);
                if pos != bloom && r.server.block_at(pos).unwrap().as_deref() == Some(BLOOM) {
                    blooms.push(pos);
                }
            }
        }
        if blooms.len() >= 2 {
            break;
        }
    }
    assert!(!blooms.is_empty(), "it spread");
    for [x, y, z] in blooms {
        assert_eq!(
            r.server.block_at([x, y - 1, z]).unwrap().as_deref(),
            Some(GRASS),
            "a new bloom at {:?} stands on grass",
            [x, y, z]
        );
    }
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_spread_into_a_claim_is_left_alone() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell_at(1, 0), r.cell_at(1, -3));
    for dx in -1..=3 {
        for dz in 0..=2 {
            let [x, y, z] = r.cell_at(dx, dz);
            r.server.set_block([x, y - 1, z], GRASS).unwrap();
        }
    }
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    // Another mod's claim over every cell above the grass but the bloom's own.
    let [x, y, z] = bloom;
    let boxes = [
        ([x - 2, y, z], [x - 1, y, z]),
        ([x + 1, y, z], [x + 2, y, z]),
        ([x - 2, y, z + 1], [x + 2, y, z + 2]),
    ];
    r.server
        .with_world(move |world| {
            use manifold_mod_types::contract::{BlockBox, BlockPos as Cell, VolumeRef};
            use manifold_server_state::protections::Protections;
            let cell = |p: [i32; 3]| Cell {
                x: p[0],
                y: p[1],
                z: p[2],
            };
            let claim = manifold_wasm_host_core::capability::protections::GuestProtection {
                volume: VolumeRef::World(*WorldSpaceId::DEFAULT.as_bytes()),
                boxes: boxes
                    .iter()
                    .map(|(a, b)| BlockBox::new(cell(*a), cell(*b)))
                    .collect(),
                node: "patina-e2e-crops.claim".into(),
                reason: manifold_l10n_types::LocalizedText {
                    key: "patina-e2e-crops.claim".into(),
                    args: Vec::new(),
                },
                until_restart: false,
            };
            if !world.contains_resource::<Protections>() {
                world.insert_resource(Protections::default());
            }
            world
                .resource_mut::<Protections>()
                .set("patina-e2e-crops", vec![claim], |_| true)
                .unwrap();
        })
        .unwrap();
    r.grow(bloom);
    let rate = support::tick_rate(&mut r.server);
    r.step(20 * rate);
    for dx in -3..=5 {
        for dz in -1..=3 {
            let pos = r.cell_at(dx, dz);
            if pos != bloom {
                assert_ne!(
                    r.server.block_at(pos).unwrap().as_deref(),
                    Some(BLOOM),
                    "no bloom in the claim, at {pos:?}"
                );
            }
        }
    }
    assert_eq!(r.stage(bloom), 4, "the bloom itself is untouched");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn picking_a_grown_bloom_gives_petals() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water, young) = (r.cell(1), r.cell(3), r.cell(-8));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    r.put(young, BLOOM);
    r.grow(bloom);
    // By day nothing grows, so what a pick does is all that changes.
    assert!(!r.time_of_day(0.5), "noon is day");
    assert_eq!((r.petals(), r.minted().len()), (0, 0), "none yet");

    // Below 4, a use changes nothing.
    assert_eq!(r.stage(young), 0);
    r.use_block(young);
    r.step(4);
    assert_eq!(
        (r.stage(young), r.petals()),
        (0, 0),
        "a young bloom gives nothing"
    );

    r.use_block(bloom);
    r.step(4);
    let problems = support::notices(&mut r.server);
    assert_eq!(r.stage(bloom), 1, "picked: {problems:#?}");
    let petals = r.petals();
    assert!((2..=4).contains(&petals), "2 to 4 petals: {petals}");
    let minted = r.minted();
    assert_eq!(minted.len(), 1, "one mint: {minted:#?}");
    let (kind, count, reason) = &minted[0];
    assert_eq!(
        (kind.as_str(), *count),
        (PETAL, petals),
        "nothing made or lost"
    );
    assert!(reason.contains("nightbloom picked"), "{reason}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn petals_overflow_at_the_feet() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    r.grow(bloom);
    assert!(!r.time_of_day(0.5), "noon is day");
    // The bag's one slot full: a stack of 16, the most a petal stacks to.
    r.server
        .with_world(|world| manifold_server_state::items::probe::give(world, "Picker", PETAL, 16))
        .unwrap()
        .expect("the bag fills");
    r.step(2);
    assert_eq!(r.petals(), 16, "the bag is full");
    let before = r.ledger().len();

    r.use_block(bloom);
    r.step(4);
    assert_eq!(r.stage(bloom), 1, "picked");
    assert_eq!(r.petals(), 16, "no room in the bag");
    let picked = r
        .minted()
        .into_iter()
        .filter(|m| m.2.contains("nightbloom picked"))
        .map(|m| m.1)
        .sum::<u64>();
    assert!((2..=4).contains(&picked), "2 to 4 petals: {picked}");
    // Where they went, as the ledger names each place.
    let after = r.ledger();
    for e in &after[before..] {
        eprintln!("ledger: {e}");
    }
    let landed: Vec<&String> = after[before..]
        .iter()
        .filter(|e| e.contains("Ground"))
        .collect();
    assert_eq!(
        landed.len(),
        1,
        "one landing on the ground: {:#?}",
        &after[before..]
    );
    assert!(
        landed[0].contains(&format!("count: {picked}")),
        "all {picked} at the player's feet: {}",
        landed[0]
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_pick_and_a_growth_in_one_tick() {
    let mut r = rig();
    let ticker = r.cell(2);
    r.put(ticker, TICKER);
    r.step(5);
    // Its timer writes it every tick; the use is heard in the next tick, with
    // that tick's run.
    r.use_block(ticker);
    r.step(1);
    let count: i64 = r.prop(ticker, "count").expect("a ticker").parse().unwrap();
    assert!(count <= 1, "the use applied, and the run with it: {count}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_bloom_catches_up() {
    let mut r = rig();
    // By day, so it does not grow while it is here: what it gains, it gains by
    // its catch-up.
    assert!(!r.time_of_day(0.5), "noon is day");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    let rate = support::tick_rate(&mut r.server);
    r.step(2 * rate);
    assert_eq!(r.stage(bloom), 0);
    // The world credits blocks with the time the server was off, up to an hour.
    r.server
        .with_world(|world| {
            use manifold_engine::world::{GameRules, RuleScope, RuleValue};
            world
                .resource_mut::<GameRules>()
                .set(
                    RuleScope::World,
                    GameRules::OFFLINE_CREDIT,
                    RuleValue::Int(1),
                )
                .unwrap();
        })
        .unwrap();
    r.step(2);
    r.no_problems();

    // Ten seconds off: about ten missed runs of a timer a second on average.
    let mut r = r.restart_after(std::time::Duration::from_secs(10));
    let stage = r.stage(bloom);
    eprintln!("after its catch-up the bloom is at stage {stage}");
    assert!(
        (1..=4).contains(&stage),
        "caught up by half its missed runs: {stage}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_restart_keeps_the_blooms() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    let rate = support::tick_rate(&mut r.server);
    for _ in 0..60 {
        if r.stage(bloom) >= 1 {
            break;
        }
        r.step(rate);
    }
    // Held still by day, so the save has a stage that stays.
    assert!(!r.time_of_day(0.5), "noon is day");
    let before = r.stage(bloom);
    assert!((1..4).contains(&before), "partly grown: {before}");
    r.no_problems();

    let mut r = r.restart();
    assert_eq!(
        r.server.block_at(bloom).unwrap().as_deref(),
        Some(BLOOM),
        "the bloom is where it was"
    );
    assert_eq!(r.stage(bloom), before, "its stage kept");
    // Its timer carries on: at night it grows on.
    assert!(r.time_of_day(0.0), "the world has night");
    r.grow(bloom);
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_live_edit_reaches_the_next_run() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);

    // A body edit: a pick leaves the bloom at stage 2.
    let text = r.crops.file("nightbloom.pta");
    let edited = text.replace("        block.stage = 1\n", "        block.stage = 2\n");
    assert_ne!(edited, text);
    let saved = r
        .crops
        .save("nightbloom.pta", &edited)
        .expect("it compiles");
    assert!(
        !saved.warnings.iter().any(|w| w.contains("P0970")),
        "a body edit needs no restart: {:#?}",
        saved.warnings
    );
    reload::reloaded_with(&mut r.server, &mut [], CROPS);
    r.grow(bloom);
    assert!(!r.time_of_day(0.5), "noon is day");
    r.use_block(bloom);
    r.step(4);
    assert_eq!(r.stage(bloom), 2, "the edited pick");
    r.no_problems();

    // An interval edit: said to need a restart, since the engine takes a block's
    // timers when the mod loads (E10).
    let every = edited.replace("on every ~grow_time", "on every grow_time");
    assert_ne!(every, edited);
    let saved = r.crops.save("nightbloom.pta", &every).expect("it compiles");
    assert!(
        saved
            .warnings
            .iter()
            .any(|w| w.contains("P0970") && w.contains("needs a restart")),
        "{:#?}",
        saved.warnings
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_setting_changed_in_data_reaches_the_built_script() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    r.grow(bloom);
    assert!(!r.time_of_day(0.5), "noon is day");
    assert_eq!(
        r.setting("petal"),
        None,
        "the definition sets no petal: the script's"
    );

    // The definition in the session's folder edited, as a creator edits data: its
    // `petal` is dew now. The mod is not built again: its component is the one
    // built with the definition as it was.
    let def = r
        .tmp
        .path()
        .join(CROPS)
        .join("assets/blocks/nightbloom.ron");
    let text = std::fs::read_to_string(&def).unwrap();
    let edited = text.replace(
        "settings: { \"grow_time\": 1.0 }",
        &format!("settings: {{ \"grow_time\": 1.0, \"petal\": \"{DEW}\" }}"),
    );
    assert_ne!(edited, text);
    std::fs::write(&def, edited).unwrap();
    let component = std::fs::read(r.crops.component()).unwrap();
    // The harness's session has no live block edits (it declares no block
    // sources), so the engine takes the data at a restart.
    let mut r = r.restart();
    assert_eq!(
        std::fs::read(r.crops.component()).unwrap(),
        component,
        "not built again"
    );
    assert_eq!(r.setting("petal").as_deref(), Some(&*format!("\"{DEW}\"")));
    assert!(!r.time_of_day(0.5), "noon is day");
    assert_eq!(r.stage(bloom), 4, "still grown");

    r.use_block(bloom);
    r.step(4);
    let problems = support::notices(&mut r.server);
    assert_eq!(r.stage(bloom), 1, "picked: {problems:#?}");
    let dew = r.held(DEW);
    assert!(
        (2..=4).contains(&dew),
        "2 to 4 of the kind the data names: {dew}"
    );
    assert_eq!(r.petals(), 0, "none of the script's default");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks-1 [B1, B3, B6, B7]: the test-only watcher (`scripts/watcher.pta`) hears
/// its own placement (seen 1), water put beside it (seen 2) and a nightbloom put
/// beside it, read as one at stage 0 (seen 3); broken, it mints a petal and drops
/// it where it stood.
#[test]
fn a_watcher_hears_its_placement_neighbours_and_break() {
    let mut r = rig();
    let (watcher, beside) = (r.cell(5), r.cell(6));
    let seen = |r: &mut Rig| r.prop(watcher, "seen").expect("a watcher");
    r.put(watcher, WATCHER);
    r.step(2);
    assert_eq!(seen(&mut r), "1", "it heard its placement");
    r.put(beside, WATER);
    r.step(2);
    assert_eq!(seen(&mut r), "2", "it heard the water beside it");
    r.put(beside, BLOOM);
    r.step(2);
    assert_eq!(seen(&mut r), "3", "it read the nightbloom beside it");
    r.put(watcher, "manifold:air");
    r.step(2);
    let dropped: Vec<_> = r
        .minted()
        .into_iter()
        .filter(|(_, _, reason)| reason.contains("watcher broken"))
        .collect();
    assert_eq!(dropped.len(), 1, "a petal for the break: {:?}", r.minted());
    assert_eq!(dropped[0].0, PETAL);
    assert_eq!(dropped[0].1, 1);
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks-1 [dec:962-966; the engine's D06]: the test-only breaker
/// (`scripts/breaker.pta`) runs every tick, so its cells come in one record. The
/// one on water fails its run each tick; the other's runs are undone with it no
/// more, so it counts on. The failure is one problem, however often it fails.
#[test]
fn a_failing_cell_is_undone_alone() {
    let mut r = rig();
    let (bad, good) = (r.cell(5), r.cell(7));
    r.put([bad[0], bad[1] - 1, bad[2]], WATER);
    r.put(bad, BREAKER);
    r.put(good, BREAKER);
    r.step(10);
    let count =
        |r: &mut Rig, pos| -> i64 { r.prop(pos, "count").expect("a breaker").parse().unwrap() };
    assert!(count(&mut r, good) > 0, "the good cell counted on");
    assert_eq!(count(&mut r, bad), 0, "the failing cell's runs were undone");
    let said: Vec<String> = support::notices(&mut r.server)
        .into_iter()
        .filter(|n| n.contains("by zero"))
        .collect();
    assert_eq!(said.len(), 1, "said once: {said:#?}");
    r.server.shutdown().unwrap();
}

/// blocks E6.3: the test-only glowcap (`scripts/glowcap.pta`) grows a stage at each
/// use, and its definition lights stage 2 (`light_level: Some(10)`, `#40C0FF`, in a
/// state), not 0 or 1. The light is the engine's for the value the script left.
#[test]
fn a_states_light_follows_the_property_its_script_changes() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, GLOWCAP);
    assert_eq!(r.light(at), [0, 0, 0], "a spore gives no light");
    r.grow_glowcap(at);
    assert_eq!(r.prop(at, "stage").as_deref(), Some("1"));
    assert_eq!(r.light(at), [0, 0, 0], "a stem gives no light");
    r.grow_glowcap(at);
    assert_eq!(r.prop(at, "stage").as_deref(), Some("2"));
    let [red, green, blue] = r.light(at);
    assert_eq!(
        blue, 10,
        "grown, it glows at its state's level: {red} {green} {blue}"
    );
    assert!(
        red < green && green < blue,
        "in its state's colour, #40C0FF: {red} {green} {blue}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks E6.1: the glowcap's look follows its stage. At 0 it draws its state's
/// whole model (the spore, the opt-in); at 1 the type's model, the stem; at 2 the
/// type's model with the cap, a part drawn only on stage 2 (the default).
#[test]
fn a_states_looks_follow_the_property_its_script_changes() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, GLOWCAP);
    assert_eq!(r.looks(at), ["patina-crops:block/spore"], "a spore");
    r.grow_glowcap(at);
    assert_eq!(r.looks(at), ["patina-crops:block/stem"], "a stem");
    r.grow_glowcap(at);
    assert_eq!(
        r.looks(at),
        ["patina-crops:block/stem", "patina-crops:block/cap"],
        "a stem and its cap"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks E6.2: a break rolls the loot table of the state broken. The glowcap's uses
/// grow it (`block.stage += 1`), and the engine breaks it as a hit's break does,
/// outside a use (`submit_cell_break`), its yield dropping onto the ground as the
/// break's loot (`manifold:block_break`). At stage 1 no state names a table, and the
/// type's one item drops: a glowcap. At stage 2 its state's table
/// (`patina-crops:glowcap`) drops in its place: three dew, and no glowcap.
#[test]
fn a_break_rolls_the_states_loot_table() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, GLOWCAP);
    r.grow_glowcap(at);
    assert_eq!(r.prop(at, "stage").as_deref(), Some("1"));
    r.break_cell(at);
    let dropped = |r: &mut Rig| -> Vec<(String, u64)> {
        r.minted()
            .into_iter()
            .map(|(kind, count, source)| {
                assert!(
                    source.contains("Loot") && source.contains("manifold:block_break"),
                    "a break's loot: {source}"
                );
                (kind, count)
            })
            .collect()
    };
    assert_eq!(
        dropped(&mut r),
        [(GLOWCAP.to_string(), 1)],
        "a stem drops the type's one item"
    );
    r.put(at, GLOWCAP);
    r.grow_glowcap(at);
    r.grow_glowcap(at);
    assert_eq!(r.prop(at, "stage").as_deref(), Some("2"));
    r.break_cell(at);
    assert_eq!(
        dropped(&mut r),
        [(GLOWCAP.to_string(), 1), (DEW.to_string(), 3)],
        "grown, its state's table drops in the type's item's place"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks E6.2 through a script: a use of a grown glowcap breaks it
/// (`world.break_block`, as the player who used it), which rolls its state's table:
/// three dew, and no glowcap. The engine plans a script break's yield since bulk-15
/// (`a4e4da8646`); before, it refused the break `other: malformed`.
#[test]
fn a_scripts_break_rolls_the_states_loot_table() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, GLOWCAP);
    r.grow_glowcap(at);
    r.grow_glowcap(at);
    r.grow_glowcap(at);
    let problems = support::notices(&mut r.server);
    assert_eq!(
        r.server.block_at(at).unwrap().as_deref(),
        Some("manifold:air"),
        "broken: {problems:#?}"
    );
    let minted = r.minted();
    assert_eq!(minted.len(), 1, "the state's table's stack: {minted:#?}");
    assert_eq!((minted[0].0.as_str(), minted[0].1), (DEW, 3));
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks-1b, E4: the test-only tally (`scripts/tally.pta`) counts on every 2 ticks:
/// a block timer counted in ticks is the engine's count of them.
#[test]
fn a_timer_in_ticks_runs_every_so_many_ticks() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, TALLY);
    r.step(20);
    let n: i64 = r.prop(at, "count").expect("a tally").parse().unwrap();
    assert!((8..=11).contains(&n), "about one run in 2 ticks of 20: {n}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The engine note of B4: the test-only sprig's code (`scripts/sprig.pta`) opens
/// with `if world.clock.is_night { return }`, which the compiled code asks once for
/// the world of a record's cells. Two sprigs, both in one record each tick they are
/// due: by day both count on; at night neither does, and nothing is said.
#[test]
fn a_world_check_stops_a_types_cells_at_night() {
    let mut r = rig();
    assert!(!r.time_of_day(0.5), "noon is day");
    let (a, b) = (r.cell(5), r.cell(6));
    r.put(a, SPRIG);
    r.put(b, SPRIG);
    r.step(10);
    let count = |r: &mut Rig, at: [i32; 3]| -> i64 {
        r.prop(at, "count").expect("a sprig").parse().unwrap()
    };
    let (day_a, day_b) = (count(&mut r, a), count(&mut r, b));
    assert!(
        (3..=9).contains(&day_a) && (3..=9).contains(&day_b),
        "by day, about one run in 2 ticks: {day_a}, {day_b}"
    );
    assert!(r.time_of_day(0.0), "midnight is night");
    let (night_a, night_b) = (count(&mut r, a), count(&mut r, b));
    r.step(20);
    assert_eq!(
        (count(&mut r, a), count(&mut r, b)),
        (night_a, night_b),
        "at night neither counts"
    );
    // By day again, both count on from where they stopped.
    assert!(!r.time_of_day(0.5), "noon again");
    r.step(20);
    assert!(
        count(&mut r, a) > night_a && count(&mut r, b) > night_b,
        "by day again both count on"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The sprig's timer, as the engine registered it.
const SPRIG_TIMER: &str = "patina-crops:Sprig.every 2t";

/// The worlds the engine holds the sprig's timer in.
fn sprig_held_in(r: &mut Rig) -> Vec<WorldSpaceId> {
    r.server
        .with_world(|world| {
            let ticks = world.resource::<manifold_server_state::block_ticks::BlockTicks>();
            let id = ticks
                .timer_by_key(SPRIG_TIMER)
                .unwrap_or_else(|| panic!("the engine registered {SPRIG_TIMER}"));
            ticks.paused_in(id)
        })
        .unwrap()
}

/// Block-timer guards (owner, 2026-12-05): the sprig's code opens with a check of
/// the world. At night it returns, and the engine holds the timer in this world
/// (`block-ticks.pause-in`): no sprig counts, and the engine hands the mod no runs
/// of it. When a sprig would have run, the mod asks the check again; by day it goes
/// on, the timer is let go (`resume-in`), and both sprigs count on.
#[test]
fn a_world_check_holds_the_types_timer_while_it_returns() {
    let mut r = rig();
    assert!(!r.time_of_day(0.5), "noon is day");
    let (a, b) = (r.cell(5), r.cell(6));
    r.put(a, SPRIG);
    r.put(b, SPRIG);
    r.step(10);
    assert!(sprig_held_in(&mut r).is_empty(), "by day it runs");
    let count = |r: &mut Rig, at: [i32; 3]| -> i64 {
        r.prop(at, "count").expect("a sprig").parse().unwrap()
    };
    assert!(r.time_of_day(0.0), "midnight is night");
    r.step(4);
    assert_eq!(
        sprig_held_in(&mut r),
        [WorldSpaceId::DEFAULT],
        "held where its check returns"
    );
    let night = (count(&mut r, a), count(&mut r, b));
    r.step(20);
    assert_eq!((count(&mut r, a), count(&mut r, b)), night, "held: none counts");
    assert!(!r.time_of_day(0.5), "noon again");
    r.step(6);
    assert!(sprig_held_in(&mut r).is_empty(), "let go by day");
    r.step(10);
    assert!(
        count(&mut r, a) > night.0 && count(&mut r, b) > night.1,
        "by day again both count on"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// Time and waiting: a paused game (`/time freeze`) holds a block's `on every` as
/// it holds waits and entity timers. A sprig counts on by day, stands still for as
/// long as the game is paused, and counts on after the resume.
#[test]
fn a_paused_game_holds_block_timers() {
    let mut r = rig();
    assert!(!r.time_of_day(0.5), "noon is day");
    let a = r.cell(5);
    r.put(a, SPRIG);
    r.step(10);
    let count = |r: &mut Rig| -> i64 { r.prop(a, "count").expect("a sprig").parse().unwrap() };
    let pause = |r: &mut Rig, paused: bool| {
        r.server
            .with_world(move |world| {
                if !world.contains_resource::<manifold_engine::sim::SimulationControl>() {
                    world.insert_resource(manifold_engine::sim::SimulationControl::default());
                }
                world
                    .resource_mut::<manifold_engine::sim::SimulationControl>()
                    .paused = paused;
            })
            .unwrap();
    };
    let before = count(&mut r);
    assert!(before > 0, "it counts by day: {before}");
    pause(&mut r, true);
    r.step(2);
    let paused = count(&mut r);
    r.step(30);
    assert_eq!(count(&mut r), paused, "a paused game holds it");
    let held = r
        .server
        .with_world(|world| {
            world
                .resource::<manifold_server_state::block_ticks::BlockTicks>()
                .held_ticks()
        })
        .unwrap();
    assert!(held >= 30, "the timers' clock stood: {held}");
    pause(&mut r, false);
    r.step(10);
    assert!(count(&mut r) > paused, "it counts on after the resume");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks-1b, E2: the test-only piñata (`scripts/pinata.pta`) rolls its loot table
/// when it breaks (`Loot.roll`) and drops what it gives where it stood: two petals,
/// made under the table.
#[test]
fn a_broken_pinata_drops_its_loot_tables_stacks() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, PINATA);
    r.step(2);
    r.put(at, "manifold:air");
    r.step(2);
    let rolled: Vec<_> = r
        .minted()
        .into_iter()
        .filter(|(_, _, source)| source.contains("pinata"))
        .collect();
    assert_eq!(rolled.len(), 1, "one roll's stack: {:?}", r.minted());
    assert_eq!((rolled[0].0.as_str(), rolled[0].1), (PETAL, 2));
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// B7: the test-only hoard (`scripts/hoard.pta`) keeps its roll in a local list. Used,
/// its table gives two stacks, made under the table: the first (two petals), taken
/// out with `remove(at:)`, reaches the player's bag; the list goes to a function that
/// drops the rest (a dew) on the ground. Nothing is left held: the run is not undone
/// as unbalanced, and nothing is said.
#[test]
fn a_kept_roll_hands_on_each_of_its_stacks() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, HOARD);
    let before = r.ledger().len();
    r.use_block(at);
    r.step(4);
    let mut rolled: Vec<_> = r
        .minted()
        .into_iter()
        .filter(|(_, _, source)| source.contains("hoard"))
        .map(|(kind, count, _)| (kind, count))
        .collect();
    rolled.sort();
    assert_eq!(
        rolled,
        [(DEW.to_string(), 1), (PETAL.to_string(), 2)],
        "one roll's two stacks: {:?}",
        r.minted()
    );
    assert_eq!(r.petals(), 2, "the first stack, in the bag");
    let after = r.ledger();
    for e in &after[before..] {
        eprintln!("ledger: {e}");
    }
    let landed: Vec<&String> = after[before..]
        .iter()
        .filter(|e| e.contains("Ground"))
        .collect();
    assert_eq!(
        landed.len(),
        1,
        "the rest on the ground: {:#?}",
        &after[before..]
    );
    assert!(landed[0].contains("count: 1"), "the dew: {}", landed[0]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// blocks-1b, E3b: the test-only keeper (`scripts/keeper.pta`) needs `Counter`, kept
/// on its cell: each run of its timer (every 2 ticks) counts on from the record the
/// last one left. Broken and placed again, the cell has a new record, from 0.
#[test]
fn a_needed_component_is_kept_on_the_cell() {
    let mut r = rig();
    let at = r.cell(5);
    let count = |r: &mut Rig| -> i64 { r.prop(at, "count").expect("a keeper").parse().unwrap() };
    // `put` steps 2 ticks itself: 22 ticks, about 11 runs.
    r.put(at, KEEPER);
    r.step(20);
    let n = count(&mut r);
    assert!((8..=12).contains(&n), "counted on from run to run: {n}");
    r.put(at, "manifold:air");
    r.step(2);
    // 5 ticks: at most 3 runs from a new record, where the old one would go on
    // past `n`.
    r.put(at, KEEPER);
    r.step(3);
    let again = count(&mut r);
    assert!(
        (1..=3).contains(&again),
        "a new record: {again} (after {n})"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// B3, the undo choice: the engine took the declarations the compiler wrote for
/// the components blocks need. The keeper's `Counter`, which keeps only a number,
/// is brought back by an editor's revert (`undo: Include`); the jar's `Stash`,
/// which keeps coins and stacks, is not (`undo: Exclude`), as the engine keeps its
/// item cells and every container's contents out of undo.
#[test]
fn a_cell_component_holding_items_is_kept_out_of_undo() {
    use manifold_world::block_model::component::{BlockComponentTable, UndoPolicy};
    let mut r = rig();
    let undo = r
        .server
        .with_world(|world| {
            let table = world.resource::<Arc<BlockComponentTable>>();
            ["patina-crops:counter", "patina-crops:stash"].map(|key| {
                table
                    .get(key)
                    .map(|(_, decl)| decl.undo)
                    .unwrap_or_else(|| panic!("the engine declares {key}"))
            })
        })
        .unwrap();
    assert_eq!(undo, [UndoPolicy::Include, UndoPolicy::Exclude]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// B3: the test-only jar (`scripts/jar.pta`) keeps coins and a stack in its cells.
/// Broken by the player, its `on broken` takes four of the coins from what it held
/// into the player's purse; the engine drops the rest where it stood: the stack on
/// the ground, the six coins to lost-and-found custody.
#[test]
fn a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, JAR);
    let before = r.ledger().len();
    r.use_block(at);
    r.step(4);
    let filled = r.ledger();
    for e in &filled[before..] {
        eprintln!("fill: {e}");
    }
    let mut minted: Vec<_> = r
        .minted()
        .into_iter()
        .filter(|(_, _, source)| source.contains("jar"))
        .map(|(kind, count, _)| (kind, count))
        .collect();
    minted.sort();
    assert_eq!(
        minted,
        [(PETAL.to_string(), 1), (PETAL.to_string(), 2)],
        "the use's two stacks"
    );
    assert!(
        filled[before..]
            .iter()
            .any(|e| e.contains(COINS) && e.contains("10")),
        "the use's ten coins: {:#?}",
        &filled[before..]
    );
    r.no_problems();
    r.break_as_player(at);
    r.step(8);
    let after = r.ledger();
    for e in &after[filled.len()..] {
        eprintln!("break: {e}");
    }
    let broke = &after[filled.len()..];
    assert_eq!(r.petals(), 1, "the stack of one, in the bag: {broke:#?}");
    let landed: Vec<&String> = broke
        .iter()
        .filter(|e| e.contains("Ground") && e.contains(PETAL))
        .collect();
    assert_eq!(landed.len(), 1, "one stack on the ground: {broke:#?}");
    assert!(
        landed[0].contains("count: 2"),
        "the other two: {}",
        landed[0]
    );
    let paid: Vec<&String> = broke
        .iter()
        .filter(|e| e.contains("purse") && e.contains("count: 4"))
        .collect();
    assert_eq!(paid.len(), 1, "four coins into the purse: {broke:#?}");
    let custody = r
        .server
        .with_world(|world| {
            let store = world.resource::<manifold_server_state::items::ItemCustodyStore>();
            let store = store.0.lock().unwrap();
            store
                .records()
                .map(|rec| format!("{:?} {:?}", rec.spec.purpose, rec))
                .collect::<Vec<_>>()
        })
        .unwrap();
    for c in &custody {
        eprintln!("custody: {c}");
    }
    assert!(
        custody
            .iter()
            .any(|c| c.starts_with("LostAndFound") && c.contains(COINS) && c.contains('6')),
        "the six coins left, in lost-and-found: {custody:#?}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// B3: the test-only chest (`scripts/chest.pta`) holds the container its definition
/// names (`patina-crops:chest`, three slots). A use fills it from code: three petals,
/// then two dew. Broken by the player, its `on broken` takes the first slot's stack
/// from what it held into the player's bag; the engine spills the rest, the dew, on
/// the ground where it stood.
#[test]
fn a_broken_chest_gives_its_first_slot_and_spills_the_rest() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, CHEST);
    let before = r.ledger().len();
    r.use_block(at);
    r.step(4);
    let filled = r.ledger();
    for e in &filled[before..] {
        eprintln!("fill: {e}");
    }
    let mut minted: Vec<_> = r
        .minted()
        .into_iter()
        .filter(|(_, _, source)| source.contains("chest"))
        .map(|(kind, count, _)| (kind, count))
        .collect();
    minted.sort();
    assert_eq!(
        minted,
        [(DEW.to_string(), 2), (PETAL.to_string(), 3)],
        "the use's two stacks"
    );
    assert_eq!(r.petals(), 0, "into the chest, not the bag");
    assert!(
        !filled[before..].iter().any(|e| e.contains("Ground")),
        "nothing on the ground: {:#?}",
        &filled[before..]
    );
    // A second use finds the petals there (`storage.has`) and adds nothing.
    r.use_block(at);
    r.step(4);
    assert_eq!(
        r.minted()
            .iter()
            .filter(|(_, _, source)| source.contains("chest"))
            .count(),
        2,
        "the chest holds its petals"
    );
    r.no_problems();
    let filled = r.ledger();
    r.break_as_player(at);
    r.step(8);
    let after = r.ledger();
    for e in &after[filled.len()..] {
        eprintln!("break: {e}");
    }
    let broke = &after[filled.len()..];
    assert_eq!(
        r.petals(),
        3,
        "the first slot's stack, in the bag: {broke:#?}"
    );
    // The chest's own drop is its break's loot; what it held is moved, not made.
    let landed: Vec<&String> = broke
        .iter()
        .filter(|e| e.starts_with("Transfer") && e.contains("Ground"))
        .collect();
    assert_eq!(landed.len(), 1, "one stack spilled: {broke:#?}");
    assert!(
        landed[0].contains(DEW) && landed[0].contains("count: 2") && landed[0].contains("spill"),
        "the two dew: {}",
        landed[0]
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The box a mason at `at` fills: the two cells above it, and those one east and one
/// north of them (`scripts/mason.pta`).
fn mason_box(at: [i32; 3]) -> Vec<[i32; 3]> {
    let [x, y, z] = at;
    let mut out = Vec::new();
    for dx in 0..=1 {
        for dy in 1..=2 {
            for dz in -1..=0 {
                out.push([x + dx, y + dy, z + dz]);
            }
        }
    }
    out
}

/// world-fill: placed, the test-only mason (`scripts/mason.pta`) starts a task that
/// waits for `world.fill` of the box above it with grass. The fill applies over
/// ticks through the engine's transactions; the task wakes with how many cells it
/// changed (8) and shows it.
#[test]
fn a_fill_is_waited_for_and_gives_its_count() {
    let mut r = rig();
    let at = r.cell(5);
    r.put(at, MASON);
    r.step(10);
    for pos in mason_box(at) {
        assert_eq!(
            r.server.block_at(pos).unwrap().as_deref(),
            Some(GRASS),
            "filled at {pos:?}"
        );
    }
    assert_eq!(
        r.prop(at, "count").as_deref(),
        Some("8"),
        "woken with its count"
    );
    assert_eq!(r.prop(at, "refused").as_deref(), Some("false"));
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// world-fill: another mod's claim covers the box, so the engine refuses the fill
/// at the call; the mason's wait fails `refused`, its `match` says so, and no cell
/// is written.
#[test]
fn a_refused_fill_fails_its_wait() {
    let mut r = rig();
    let at = r.cell(7);
    let [x, y, z] = at;
    r.server
        .with_world(move |world| {
            use manifold_mod_types::contract::{BlockBox, BlockPos as Cell, VolumeRef};
            use manifold_server_state::protections::Protections;
            let claim = manifold_wasm_host_core::capability::protections::GuestProtection {
                volume: VolumeRef::World(*WorldSpaceId::DEFAULT.as_bytes()),
                boxes: vec![BlockBox::new(
                    Cell {
                        x,
                        y: y + 1,
                        z: z - 1,
                    },
                    Cell {
                        x: x + 1,
                        y: y + 2,
                        z,
                    },
                )],
                node: "patina-e2e-crops.claim".into(),
                reason: manifold_l10n_types::LocalizedText {
                    key: "patina-e2e-crops.claim".into(),
                    args: Vec::new(),
                },
                until_restart: false,
            };
            if !world.contains_resource::<Protections>() {
                world.insert_resource(Protections::default());
            }
            world
                .resource_mut::<Protections>()
                .set("patina-e2e-crops", vec![claim], |_| true)
                .unwrap();
        })
        .unwrap();
    r.put(at, MASON);
    r.step(10);
    assert_eq!(
        r.prop(at, "refused").as_deref(),
        Some("true"),
        "the wait failed"
    );
    assert_eq!(r.prop(at, "count").as_deref(), Some("0"));
    for pos in mason_box(at) {
        assert_ne!(
            r.server.block_at(pos).unwrap().as_deref(),
            Some(GRASS),
            "nothing written at {pos:?}"
        );
    }
    r.server.shutdown().unwrap();
}
