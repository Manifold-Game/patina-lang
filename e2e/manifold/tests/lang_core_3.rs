//! lang-core-3 (`specs/lang-core-3.md`): time and events, in a headless Manifold
//! server.
//!
//! - `on tick` runs once a tick (I2), and a timer whose code waits skips its runs
//!   while that code still waits (I3).
//! - `on settings_changed` hears an editor's change of the component's settings,
//!   with why (I8).
//! - `on dawn` hears the sun come up, and `world.clock.now` is the time of day (I6).
//! - A `wait until` over its component's state is rechecked only when that state
//!   changes, and one over anything else every tick (I5).
//!
//! The mod is written here: one world component, `Clock3` (or `Fuse`, for I5).

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-core3";
const PACK: &str = "patina-core3-pack";
const CLOCK: &str = "patina-core3:clock3";
const CLOCK_PUBLIC: &str = "patina-core3:clock3--public";
const CLOCK_SETTINGS: &str = "patina-core3:clock3--settings";

const MOD_TOML: &str = r#"[package]
id = "patina-core3"
name = "patina-core3"
display_name = "Patina lang-core-3"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_core3.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

/// The world's components: `components`, by key.
fn world(components: &[&str]) -> String {
    let keys: Vec<String> = components.iter().map(|c| format!("{c:?}")).collect();
    format!(
        "ScopeComponents(\n    id: \"patina-core3:world\",\n    scope: World,\n    components: [{}],\n)\n",
        keys.join(", ")
    )
}

const CLOCK3: &str = "component Clock3 {
    let pace = 1.0
    sync var ticks = 0
    sync var laps = 0
    sync var ends = 0
    sync var dawns = 0
    sync var changes = 0
    sync var last = 0
    sync var shown = \"\"

    on tick {
        ticks += 1
    }

    on every 1s {
        laps += 1
        wait 2.5s
        ends += 1
    }

    on dawn {
        dawns += 1
        shown = \"{world.clock.now}\"
    }

    on settings_changed(why: SettingsChange) {
        changes += 1
        match why {
            .edited => said(1)
            .reset => said(2)
            .new_default => said(3)
            .cleared => said(4)
        }
    }

    fn said(n: int) {
        last = n
    }
}
";

struct Rig {
    _session: Session,
    server: Server,
    _ada: manifold_mod_test::Client,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    rig_of("clock3.pta", CLOCK3, CLOCK)
}

/// The mod of one script, `name`, whose one component `component` is the world's.
fn rig_of(name: &str, script: &str, component: &str) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(
        &dir,
        "data/scope_components/world.ron",
        &world(&[component]),
    );
    support::write(&dir, &format!("scripts/{name}"), script);
    let mut session = Session::open(&dir, &[]);
    session.build().expect("the mod compiles");
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 20).unwrap();
    Rig {
        _session: session,
        server,
        _ada: ada,
        _tmp: tmp,
    }
}

/// The world's carrier: the entity carrying `Clock3`.
fn carrier(server: &mut Server) -> u64 {
    carrier_of(server, CLOCK)
}

/// The entity carrying part `key`.
fn carrier_of(server: &mut Server, key: &'static str) -> u64 {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(manifold_ecs::Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
        .expect("the world's carrier")
}

/// `Clock3`'s synced vars: the six ints, then `shown`.
fn read(server: &mut Server) -> ([i64; 6], String) {
    let c = carrier(server);
    let b = support::part(server, c, CLOCK_PUBLIC);
    let at = &mut 0;
    let mut ints = [0; 6];
    for i in &mut ints {
        *i = support::int_at(&b, at);
    }
    let n = support::varint(&b, at) as usize;
    let shown = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
    (ints, shown)
}

#[test]
fn on_tick_runs_each_tick_and_a_waiting_timer_skips_while_it_waits() {
    let mut r = rig();
    let ([t0, ..], _) = read(&mut r.server);
    let rate = i64::from(support::tick_rate(&mut r.server));
    // Ten seconds.
    r.server.step(10 * rate as u32).unwrap();
    let ([t1, laps, ends, ..], _) = read(&mut r.server);
    assert_eq!(t1 - t0, 10 * rate, "`on tick` ran once a tick");
    // A run every second; each one's code waits two and a half seconds, so the
    // two runs after it skip: a lap every three seconds.
    assert!((3..=4).contains(&laps), "laps {laps}");
    assert!(
        laps - ends == 0 || laps - ends == 1,
        "laps {laps}, ends {ends}"
    );
    assert!(support::problems(&mut r.server).is_empty());
}

#[test]
fn settings_changed_hears_an_editor_s_change() {
    let mut r = rig();
    let c = carrier(&mut r.server);
    let ([.., changes, why], _) = {
        let (ints, s) = read(&mut r.server);
        ([ints[4], ints[5]], s)
    };
    assert_eq!((changes, why), (0, 0));
    support::set_setting(
        &mut r.server,
        c,
        CLOCK_SETTINGS,
        0,
        manifold_engine::dyn_value::DynScalar::F64(2.0),
    );
    r.server.step(3).unwrap();
    let (ints, _) = read(&mut r.server);
    assert_eq!((ints[4], ints[5]), (1, 1), "heard once, as an edit");
    assert!(support::problems(&mut r.server).is_empty());
}

#[test]
fn dawn_is_heard_and_the_clock_reads_the_time_of_day() {
    let mut r = rig();
    // The test world has no day of its own: give it one, of twenty minutes.
    r.server
        .with_world(|world| {
            // On the equator with no tilt: the sun rises at a quarter of the day.
            world.insert_resource(manifold_engine::world::PlanetParams {
                axial_tilt_deg: 0.0,
                year_length_days: 365,
                day_length_secs: 1200.0,
                latitude_deg: 0.0,
                gravitational_parameter: 3.986e14,
                planet_radius_km: 6371.0,
            });
            if !world.contains_resource::<manifold_engine::world::WorldSun>() {
                world.insert_resource(manifold_engine::world::WorldSun::default());
            }
        })
        .unwrap();
    // Just before dawn (a quarter of the day), then just after.
    for fraction in [0.2f64, 0.3] {
        r.server
            .with_world(move |world| {
                if world.contains_resource::<manifold_engine::world::WorldClock>() {
                    let clock = world.resource_mut::<manifold_engine::world::WorldClock>();
                    clock.days_since_epoch = clock.days_since_epoch.floor() + fraction;
                }
                // The time of day `sun-of` answers with, which this world's time
                // phase does not move (it has no declared sky).
                if world.contains_resource::<manifold_server_state::world_time::WorldTime>() {
                    world
                        .resource_mut::<manifold_server_state::world_time::WorldTime>()
                        .time_of_day = fraction as f32;
                }
            })
            .unwrap();
        r.server.step(2).unwrap();
    }
    let (ints, shown) = read(&mut r.server);
    let sky = r
        .server
        .with_world(|world| {
            let clock = world.contains_resource::<manifold_engine::world::WorldClock>();
            let days = clock.then(|| {
                world
                    .resource::<manifold_engine::world::WorldClock>()
                    .days_since_epoch
            });
            let sun = manifold_server_state::world_clock::sun_state(
                world,
                manifold_world::WorldSpaceId::DEFAULT,
            );
            format!("clock {clock} days {days:?} sun {sun:?}")
        })
        .unwrap();
    eprintln!("dawns {}, shown {shown:?}; {sky}", ints[3]);
    assert_eq!(ints[3], 1, "one dawn");
    // At 0.3 of the day the clock reads 07:12 (or a minute on, as it moves).
    assert!(shown.starts_with("07:1"), "{shown:?}");
}

// ---- I5: `wait until` rechecked only when what it reads changes -------------------

const FUSE: &str = "patina-core3:fuse";
const FUSE_PUBLIC: &str = "patina-core3:fuse--public";
const FUSE_SETTINGS: &str = "patina-core3:fuse--settings";

/// Four waits, started on the first tick: over a var a timer lowers each second,
/// over a setting, over a call, and a race over a call that waits on the var.
const FUSE_SRC: &str = "component Fuse {
    let length = 1
    var hp = 3
    var lit = false
    sync var burnt = 0
    sync var snuffed = 0
    sync var polled = 0
    sync var raced = 0

    on tick {
        if !lit {
            lit = true
            start burn()
            start snuff()
            start poll()
            start race()
        }
    }

    on every 1s {
        if hp > 0 {
            hp -= 1
        }
    }

    fn burn() {
        wait until hp <= 0
        burnt += 1
    }

    fn snuff() {
        wait until length <= 0
        snuffed += 1
    }

    fn poll() {
        wait until low()
        polled += 1
    }

    fn low() -> bool {
        return hp < 1
    }

    fn down() {
        wait until hp <= 0
    }

    fn race() {
        wait first {
            down() => {}
            100s => {}
        }
        raced += 1
    }
}
";

/// `Fuse`'s synced vars: burnt, snuffed, polled, raced.
fn fuse_ints(server: &mut Server) -> [i64; 4] {
    let c = carrier_of(server, FUSE);
    let b = support::part(server, c, FUSE_PUBLIC);
    let at = &mut 0;
    let mut ints = [0; 4];
    for i in &mut ints {
        *i = support::int_at(&b, at);
    }
    ints
}

#[test]
fn a_wait_until_is_rechecked_only_when_what_it_reads_changes() {
    use manifold_mod_types::tasks::TaskWatch;
    use patina_manifold::decls::type_id;
    let mut r = rig_of("fuse.pta", FUSE_SRC, FUSE);
    let c = carrier_of(&mut r.server, FUSE);
    let me = support::durable(&mut r.server, c);
    let rate = support::tick_rate(&mut r.server);
    let hp = |server: &mut Server| support::first_int(server, c, FUSE);
    // Four paused calls, each woken as its wait reads.
    let waits = support::tasks(&mut r.server, MOD);
    assert_eq!(waits.len(), 4, "{waits:#?}");
    let watching = |part: &str| {
        vec![TaskWatch {
            entity: me,
            component: type_id(part),
        }]
    };
    let by_part = |part: &str| {
        waits
            .iter()
            .filter(|(_, t)| t.wake.changed == watching(part))
            .count()
    };
    assert_eq!(
        by_part(FUSE),
        1,
        "`burn` watches the var's part: {waits:#?}"
    );
    assert_eq!(by_part(FUSE_SETTINGS), 1, "`snuff` watches the settings");
    // The race polls its call every tick, as before; the others wait on nothing
    // but what they read.
    for (_, t) in &waits {
        assert_eq!(
            t.wake.every_tick,
            t.wake.changed.is_empty(),
            "a wait that watches nothing is checked every tick: {t:#?}"
        );
    }
    let watcher = |server: &mut Server| {
        support::tasks(server, MOD)
            .into_iter()
            .find(|(_, t)| t.wake.changed == watching(FUSE))
            .map(|(_, t)| t.paused_at)
    };
    // Until the var reaches 0, `burn` is resumed only when the var changes: a few
    // times, not each tick.
    let mut pauses = std::collections::BTreeSet::new();
    let mut ticks = 0;
    while hp(&mut r.server) > 0 {
        pauses.extend(watcher(&mut r.server));
        r.server.step(1).unwrap();
        ticks += 1;
        assert!(ticks < 5 * rate, "the var reaches 0 in three seconds");
    }
    eprintln!(
        "`burn` paused at {} ticks of the {ticks} it waited: {pauses:?}",
        pauses.len()
    );
    assert!(ticks >= rate, "{ticks} ticks");
    assert!(
        pauses.len() <= 6,
        "resumed {} times in {ticks} ticks: {pauses:?}",
        pauses.len()
    );
    // It ends within a tick or two of the change; so do the race's call and the
    // call that is checked every tick.
    r.server.step(2).unwrap();
    let [burnt, snuffed, polled, raced] = fuse_ints(&mut r.server);
    assert_eq!((burnt, polled, raced), (1, 1, 1));
    assert_eq!(snuffed, 0);
    // A setting's change wakes the wait over it.
    support::set_setting(
        &mut r.server,
        c,
        FUSE_SETTINGS,
        0,
        manifold_engine::dyn_value::DynScalar::I64(0),
    );
    r.server.step(2).unwrap();
    assert_eq!(
        fuse_ints(&mut r.server)[1],
        1,
        "the setting's change woke it"
    );
    assert!(support::tasks(&mut r.server, MOD).is_empty());
    assert!(support::problems(&mut r.server).is_empty());
}

// ---- I7: a `sync` event heard by client code on a player's machine -----------------

mod synced {
    use super::support::{self, Session, copy_sources, player_pack, repo};
    use manifold_client_state::overlay::protocol::FrameShape;
    use manifold_mod_test::{
        ModTest, Presser, PresserOptions, ServeOptions, Server, Viewer, ViewerOptions,
    };

    const MOD: &str = "patina-grapple";
    const DT: f32 = 1.0 / 60.0;

    const GRAPPLE_PARTS: &[&str] = &[
        "patina-grapple:grapple",
        "patina-grapple:grapple--public",
        "patina-grapple:grapple--settings",
        "base:cooldown",
        "base:cooldown--settings",
        "patina-grapple:spotter",
        "patina-grapple:spotter--public",
    ];

    /// A body's component whose use raises a `sync` event, and client code that
    /// counts it and draws while it has heard one; and a plain event, which no
    /// machine but the server hears.
    const HERO: &str = "component Hero {
    sync var level = 1
    sync event leveled_up(level: int)

    on use(other) {
        level += 1
        emit leveled_up(level)
    }
}

client component HeroLook {
    needs hero: Hero
    var flashes = 0

    on hero.leveled_up(level: int) {
        flashes += level
    }

    on frame {
        if flashes > 0 {
            draw.line(from: entity.socket(@base:hand_r), to: entity.socket(@base:hand_r))
        }
    }
}
";

    struct Rig {
        _session: Session,
        server: Server,
        presser: Presser,
        viewer: Viewer,
        _tmp: tempfile::TempDir,
    }

    fn rig() -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(MOD);
        copy_sources(MOD, &dir);
        std::fs::write(dir.join("scripts").join("hero.pta"), HERO).unwrap();
        // The stand-ins' data, and base-logic's Cooldown and base-player's Pull with what
        // they need (ladder-on-base).
        let deps = support::standins_and_base_in(tmp.path(), &["base-logic", "base-player"]);
        let mut session = Session::open(&dir, &deps);
        let grapple = session.file("grapple.pta");
        session
            .save("grapple.pta", &grapple)
            .expect("the grapple and the hero compile");
        let players = tmp.path().join("patina-e2e-core3");
        let mut carried: Vec<&str> = GRAPPLE_PARTS.to_vec();
        carried.extend([
            "patina-grapple:hero",
            "patina-grapple:hero--public",
            "patina-grapple:hero_look",
        ]);
        player_pack(&players, "patina-e2e-core3", &carried, true);
        support::players_on_base_player(&players);
        let mut test = ModTest::at(&dir);
        for d in &deps {
            test = test.with_dev_mod(d);
        }
        let booted = test
            .with_dev_mod(&players)
            .boot()
            .expect("the mod boots");
        let mut server = booted
            .serve_with(
                ServeOptions::default()
                    .development()
                    .fill_block("patina-e2e-core3:floor"),
            )
            .expect("a development session");
        let mut presser = server
            .join_presser(
                "Hero",
                PresserOptions {
                    latency_ticks: 2,
                    predict_movement: false,
                },
            )
            .expect("a player joins");
        let mut viewer = server
            .join_viewer("Watcher", ViewerOptions { player_model: None })
            .expect("another player joins");
        server
            .step_with_viewers(&mut [&mut presser], &mut [&mut viewer], 60)
            .unwrap();
        Rig {
            _session: session,
            server,
            presser,
            viewer,
            _tmp: tmp,
        }
    }

    fn lines(viewer: &Viewer) -> usize {
        viewer
            .shapes(MOD)
            .iter()
            .filter(|s| matches!(s.shape, FrameShape::Line { .. }))
            .count()
    }

    #[test]
    fn a_sync_event_reaches_client_code_on_a_player_s_machine() {
        let mut r = rig();
        r.viewer.frame(DT);
        assert_eq!(lines(&r.viewer), 0, "nothing heard yet");
        let hero = r.presser.player_id().unwrap();
        let watcher = r.viewer.player_id().unwrap();
        let hero_body = support::body_of(&mut r.server, hero).unwrap();
        let watcher_body = support::body_of(&mut r.server, watcher).unwrap();
        // The watcher uses the hero: the server raises `leveled_up`, and sends it.
        support::use_entity(&mut r.server, watcher_body, hero_body);
        r.server
            .step_with_viewers(&mut [&mut r.presser], &mut [&mut r.viewer], 5)
            .unwrap();
        r.viewer.frame(DT);
        r.viewer.frame(DT);
        let level = support::part(&mut r.server, hero_body, "patina-grapple:hero--public");
        eprintln!("the hero's public part: {level:?}");
        eprintln!(
            "lines {}; problems {:?}; server {:?}",
            lines(&r.viewer),
            r.viewer.problems(),
            support::problems(&mut r.server)
        );
        assert!(support::problems(&mut r.server).is_empty());
        assert!(r.viewer.problems().is_empty(), "{:?}", r.viewer.problems());
        assert!(lines(&r.viewer) >= 1, "the watcher's machine heard it");
    }
}
