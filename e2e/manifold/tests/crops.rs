//! Rung 11 end to end: the nightbloom of `examples/scripts/06-crops`, a block with
//! a timer, a use and a catch-up, as the example writes it
//! (`tests/mods/patina-crops`, with the mod's own keys and a `grow_time` of a
//! second in its definition so a test sees it grow).
//!
//! - `a_bloom_grows_at_night_near_water`: at night a bloom near water rises
//!   stage by stage, never past 4; one far from water stays where it is.
//! - `a_bloom_stands_still_by_day`: by day nothing grows, near water or not.
//! - `picking_a_grown_bloom_resets_it`: a use at stage 4 mints petals, gives them
//!   to the player and sets stage 1, with no problem.
//! - `a_pick_and_a_growth_in_one_tick`: a use and a timer run write one cell in
//!   one tick (E18): both apply, and neither is refused as busy.
//!
//! A use is queued as the engine's use of a usable block queues one
//! (`block_events::queue_use`); the time of day is set on the world's clock. The
//! headless session's world has no sky, so no night (`sun-of` says no day, and a
//! bloom never grows, as the language says of such a world): the rig gives it the
//! engine's test planet first.

mod support;

use std::sync::Arc;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use manifold_world::{BlockPos, BlockRegistry, WorldSpaceId};
use support::{Session, copy_sources, player_pack};

const CROPS: &str = "patina-crops";
const PACK: &str = "patina-e2e-crops";
const BLOOM: &str = "patina-crops:nightbloom";
const WATER: &str = "patina-crops:water";
const TICKER: &str = "patina-crops:ticker";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

struct Rig {
    #[allow(dead_code)]
    crops: Session,
    server: Server,
    presser: Presser,
    /// The player's connection, their body and its lasting id.
    peer: u64,
    body: (u64, u64),
    /// Where they stand.
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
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
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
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
    Rig {
        crops,
        server,
        presser,
        peer,
        body: (body, id),
        at,
        _tmp: tmp,
    }
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], ticks)
            .unwrap();
    }

    /// The cell `dx` blocks along x from the player's feet.
    fn cell(&self, dx: i32) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + dx,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32,
        ]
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

    fn stage(&mut self, pos: [i32; 3]) -> i64 {
        let text = self.prop(pos, "stage").expect("a bloom");
        text.parse().unwrap()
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
                let sun = manifold_server_state::world_clock::sun_state(world, WorldSpaceId::DEFAULT);
                eprintln!("the sun: {:?}", sun.phase);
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
                let value = manifold_server_state::script_edit::block_at(
                    world,
                    WorldSpaceId::DEFAULT,
                    at,
                )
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
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "it only rises: {seen:?}");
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
fn picking_a_grown_bloom_resets_it() {
    let mut r = rig();
    assert!(r.time_of_day(0.0), "the world has night");
    let (bloom, water) = (r.cell(1), r.cell(3));
    r.put(water, WATER);
    r.put(bloom, BLOOM);
    let rate = support::tick_rate(&mut r.server);
    for _ in 0..120 {
        if r.stage(bloom) == 4 {
            break;
        }
        r.step(rate);
    }
    assert_eq!(r.stage(bloom), 4, "fully grown");
    r.use_block(bloom);
    r.step(4);
    let problems = support::notices(&mut r.server);
    assert_eq!(r.stage(bloom), 1, "picked: {problems:#?}");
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
