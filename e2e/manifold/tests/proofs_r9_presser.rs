//! Entity traces agree exactly, by rewinding everything (decisions, "Input and
//! prediction"), seen from the predicting player's side: on the test mod
//! `tests/mods/patina-r9-presser` (`scripts/spotter.pta`), whose `Spotter` traces the
//! entities along the aim on each press, predicted, and counts what it met, its
//! distance and whether the hit named a region. Each press's writes are compared with
//! the server's run of it, so a hit whose distance differs by one bit on the two
//! machines is undone and reported as a divergence.
//!
//! The predicting player is the harness's seeing presser
//! (`Server::join_presser_seeing`): it holds every other entity in its view as a game
//! client does (the client's dispatch and replication drain, its interpolation clock,
//! the session's models and the characters' poses), and each input frame claims the
//! instant its last frame drew them (`view_render_tick`), which the server rewinds that
//! input's trace to.
//!
//! - `a_characters_hit_volumes_are_traced_alike_on_both_machines`: base-creatures'
//!   boar, a character whose model has hit volumes, wanders ahead, and each press aims
//!   where the presser drew it. A press every other tick meets its volumes, posed on
//!   the presser's machine by the server's function for the instant drawn, and names
//!   their region; every press decides alike to the bit on both machines (nothing
//!   undone, nothing diverged, the same total of distances).
//! - `an_agent_on_a_path_is_traced_alike_on_both_machines`: an agent of the test's own
//!   (a body box, the engine's path follower) walks a placed road straight at the
//!   presser, so each press meets it at a different distance. A press every other
//!   tick meets its box where the presser drew it on its path, and the server's
//!   rewound trace meets it at the same instant: every press decides alike to the bit.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-r9-presser";
const PACK: &str = "patina-e2e-r9-presser";
const SPOT: &str = "patina-r9-presser:spot";
const PUBLIC: &str = "patina-r9-presser:spotter--public";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 3;

/// The test's agent: a body a player's size (the pack's player body, so a trace
/// tests its box) that walks by the engine's path follower.
fn walker() -> String {
    format!(
        r#"Archetype(id: "{PACK}:walker", persistence: Session,
    spatial_layers: ["{MOD}:creature"],
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (),
        "manifold-sim:body-ref": (body: "{PACK}:frame"),
        "manifold-nav:locomotion": (profile: "{MOD}:walker"),
        "manifold-nav:path-follower": (speed: 3.0),
    }})
"#
    )
}

struct Rig {
    server: Server,
    presser: Presser,
    /// Where the presser's body stands.
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The mod built, a development session serving it beside base-creatures (with the
/// models, so the server poses hit volumes), the players' bodies carrying the
/// spotter, and a seeing presser standing on the floor, comparing its predictions.
fn rig() -> Rig {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let base = support::base_packs(&["base-creatures"]);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[&format!("{MOD}:spotter"), PUBLIC], true);
    // base-creatures needs base-player, which designates a body too: the pack that
    // gives the players its own depends on it.
    support::players_on_base(&pack, &[]);
    support::write(&pack, "data/archetypes/walker.ron", &walker());
    let mut test = ModTest::at(&dir);
    for d in &base {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&pack).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor"))
                .with_model_catalog(),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser_seeing(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: true,
            },
        )
        .expect("a seeing presser joins");
    assert!(presser.sees());
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("its body");
    presser.predict_from_now().unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    support::watch(&mut server, &mut presser, &mut []);
    let at = support::position(&mut server, body);
    presser.take_cues();
    Rig {
        server,
        presser,
        at,
        _tmp: tmp,
    }
}

/// The spotter's part: the presses that met something, those whose hit named a
/// region, the last distance and the total of every distance met.
#[derive(Clone, Copy, Debug)]
struct Spotter {
    spotted: i64,
    regioned: i64,
    last: f64,
    total: f64,
}

fn spotter(bytes: &[u8]) -> Spotter {
    let mut at = 0;
    Spotter {
        spotted: support::int_at(bytes, &mut at),
        regioned: support::int_at(bytes, &mut at),
        last: support::f64_at(bytes, &mut at),
        total: support::f64_at(bytes, &mut at),
    }
}

impl Rig {
    fn step(&mut self, n: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], n)
            .unwrap();
    }

    /// The spotter as the presser's machine shows it now (its predictions applied).
    fn shown(&self) -> Spotter {
        spotter(
            &self
                .presser
                .shown(PUBLIC)
                .expect("the presser shows its spotter"),
        )
    }

    /// The spotter as the server holds it on the presser's body.
    fn held(&mut self) -> Spotter {
        let player = self.presser.player_id().unwrap();
        let body = support::body_of(&mut self.server, player).unwrap();
        spotter(&support::part(&mut self.server, body, PUBLIC))
    }

    /// Press the spotter `n` times, each press one tick and a tick let go (a held key
    /// is one press), calling `aim` before each press and `each` after each step; then
    /// wait for every answer. What the presser's machine showed after its last press,
    /// and every distance it predicted.
    fn spot(
        &mut self,
        n: u32,
        mut aim: impl FnMut(&mut Self),
        mut each: impl FnMut(&mut Self),
    ) -> (Spotter, Vec<f64>) {
        let mut distances = Vec::new();
        let mut before = self.shown().spotted;
        let mut last = self.shown();
        for _ in 0..n {
            aim(self);
            self.presser.press(SPOT).unwrap();
            last = self.shown();
            if last.spotted > before {
                distances.push(last.last);
            }
            before = last.spotted;
            // The press's tick, then one with nothing held.
            for _ in 0..2 {
                self.step(1);
                each(self);
            }
        }
        support::until_answered(&mut self.server, &mut self.presser, &mut []);
        (last, distances)
    }

    /// The presser's eye: its feet as its machine holds them and the pack's camera
    /// height.
    fn eye(&self) -> glam::Vec3 {
        self.presser.position() + glam::Vec3::new(0.0, 1.6, 0.0)
    }

    /// Face `target` from the eye.
    fn face(&mut self, target: glam::Vec3) {
        let d = target - self.eye();
        let flat = (d.x * d.x + d.z * d.z).sqrt();
        // `manifold_player::forward`: (-cos p sin y, sin p, -cos p cos y).
        let yaw = (-d.x).atan2(-d.z);
        let pitch = d.y.atan2(flat);
        self.presser.look(yaw, pitch);
        let dir = manifold_player::forward(yaw, pitch);
        assert!(
            dir.dot(d.normalize()) > 0.999,
            "faced {target:?}: {dir:?} against {:?}",
            d.normalize()
        );
    }
}

#[test]
fn a_characters_hit_volumes_are_traced_alike_on_both_machines() {
    let mut r = rig();
    // The boar four metres ahead, beside nothing else.
    let ahead = r.at + glam::Vec3::new(0.0, 0.0, -4.0);
    let boar = support::spawn(&mut r.server, "base:boar", ahead);
    r.step(60);

    // The presser's machine holds it as a character with hit volumes, posed.
    let volumed = r
        .presser
        .world()
        .hecs_ref()
        .query::<&manifold_client_state::RemoteAnim>()
        .iter()
        .filter(|(_, anim)| {
            anim.traced_rig()
                .is_some_and(|rig| rig.model.hit_set.is_some())
                && anim.head().is_some()
        })
        .count();
    assert_eq!(
        volumed,
        1,
        "the presser's machine holds the boar's hit volumes; it sees {:?}",
        r.presser.seen()
    );

    // It wanders as a boar does: each press aims where the presser's machine drew it
    // last, as a player keeps a moving thing in their sights.
    let aim = |r: &mut Rig| {
        let drawn = r
            .presser
            .world()
            .hecs_ref()
            .query::<(
                &manifold_client_state::RemoteAnim,
                &manifold_player::presented::RemoteSamples,
            )>()
            .iter()
            .find_map(|(_, (_, ring))| ring.newest().map(|sample| sample.position))
            .expect("the presser draws the boar");
        eprintln!(
            "aim: the boar drawn at {drawn:?}, the presser at {:?}, spotted {}",
            r.presser.position(),
            r.shown().spotted
        );
        r.face(drawn + glam::Vec3::new(0.0, 0.45, 0.0));
    };
    let at = support::position(&mut r.server, boar);
    aim(&mut r);
    r.step(LATENCY * 2 + 4);
    let before = r.held();
    let (predicted, distances) = r.spot(40, aim, |_| {});
    let held = r.held();
    let now = support::position(&mut r.server, boar);
    eprintln!(
        "the boar stood at {at:?}, then {now:?}; {} presses met it, {} named a region; \
         distances {:?}",
        held.spotted - before.spotted,
        held.regioned - before.regioned,
        distances
    );
    support::quiet(&mut r.presser);
    assert!(
        support::notices(&mut r.server).is_empty(),
        "{:#?}",
        support::notices(&mut r.server)
    );
    let met = held.spotted - before.spotted;
    assert!(met >= 30, "most presses met the boar: {met} of 40");
    assert_eq!(
        held.regioned - before.regioned,
        met,
        "every hit on the boar met its volumes and named their region"
    );
    assert_eq!(
        predicted.spotted, held.spotted,
        "the same hits on both machines"
    );
    assert_eq!(
        predicted.total.to_bits(),
        held.total.to_bits(),
        "the same distances to the bit: {} and {}",
        predicted.total,
        held.total
    );
    assert_eq!(predicted.last.to_bits(), held.last.to_bits());
    r.server.shutdown().unwrap();
}

#[test]
fn an_agent_on_a_path_is_traced_alike_on_both_machines() {
    let mut r = rig();
    // The road from 15 m ahead to 5 m ahead, and the walker at its start.
    let start = r.at + glam::Vec3::new(0.0, 0.0, -15.0);
    let road = support::spawn(&mut r.server, &format!("{MOD}:road"), start);
    let walker = support::spawn(&mut r.server, &format!("{PACK}:walker"), start);
    r.step(LATENCY * 2 + 10);
    r.face(r.eye() + glam::Vec3::new(0.0, 0.0, -1.0));
    r.step(4);
    let before = r.held();

    // Told to follow it, as `PathFollower.follow` tells it: it walks straight at the
    // presser, a body's width a few ticks.
    r.server
        .with_world(move |world| {
            manifold_server_state::nav::path::start(
                world,
                Entity::from_bits(walker).unwrap(),
                Entity::from_bits(road).unwrap(),
                None,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap()
        .expect("the follower starts");
    let rate = support::tick_rate(&mut r.server);
    let mut on_path_server = 0;
    let mut on_path_presser = 0;
    let (predicted, distances) = r.spot(
        rate * 3 / 2,
        |_| {},
        |r| {
            let on_path = r
                .server
                .with_world(move |world| {
                    world
                        .hecs_ref()
                        .get::<&manifold_ecs::Tracked<manifold_player::components::ActivePath>>(
                            Entity::from_bits(walker).unwrap().0,
                        )
                        .is_ok_and(|p| p.get().0.is_some())
                })
                .unwrap();
            on_path_server += i32::from(on_path);
            let seen = r
                .presser
                .world()
                .hecs_ref()
                .query::<&manifold_client_state::motion::AgentTimeline>()
                .iter()
                .any(|(_, timeline)| {
                    timeline
                        .governing(f64::MAX)
                        .is_some_and(|(_, segment)| segment.is_some())
                });
            on_path_presser += i32::from(seen);
        },
    );
    let held = r.held();
    let end = support::position(&mut r.server, walker);
    let met = held.spotted - before.spotted;
    let mut distinct = distances.clone();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup();
    eprintln!(
        "{met} presses met the walker ({} distinct distances, {:?} to {:?}); it was on a \
         path segment for {on_path_server} ticks on the server and {on_path_presser} on \
         the presser's machine; it ended at {end:?}",
        distinct.len(),
        distances.first(),
        distances.last()
    );
    support::quiet(&mut r.presser);
    assert!(
        support::notices(&mut r.server).is_empty(),
        "{:#?}",
        support::notices(&mut r.server)
    );
    assert!(
        on_path_server > 10 && on_path_presser > 10,
        "the walker walked on a path segment: {on_path_server} and {on_path_presser} ticks"
    );
    assert!(met >= i64::from(rate), "most presses met the walker: {met}");
    assert!(
        distinct.len() >= 20,
        "the walker came closer between presses: {distinct:?}"
    );
    assert_eq!(held.regioned, before.regioned, "a box names no region");
    assert_eq!(
        predicted.spotted, held.spotted,
        "the same hits on both machines"
    );
    assert_eq!(
        predicted.total.to_bits(),
        held.total.to_bits(),
        "the same distances to the bit: {} and {}",
        predicted.total,
        held.total
    );
    assert_eq!(predicted.last.to_bits(), held.last.to_bits());
    r.server.shutdown().unwrap();
}
