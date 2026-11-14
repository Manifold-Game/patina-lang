//! Rung 8 end to end: trait objects across mods, through the freeze spell of
//! `examples/scripts/09-freeze-spell`.
//!
//! Three mods, as the example has them: the trait `Freezable` in the base library
//! (here `tests/mods/base-standins`, a data pack with one script and nothing to
//! run), the caster `tests/mods/patina-nova` (the example's frost nova on the
//! player's body, with the mod's own action; and a `Puddle` that offers the trait
//! in the caster's own mod), and `tests/mods/patina-belt` (a `Conveyor` with the
//! example's body and a `Crate` that leaves `is_frozen` to the trait's default).
//! The nova and the belt each depend on the stand-ins and not on each other: the
//! nova's call reaches the belt's code through the engine's calls between mods, by
//! ids both compilers derive from the trait alone.
//!
//! The nova's press is server code (no `predicted`): the player's machine relays
//! the key and the server's handler runs a tick later.
//!
//! - `a_nova_freezes_what_any_mod_offers`: a press freezes the puddle, a conveyor
//!   and a crate in range and not a conveyor out of range; the recharge refuses a
//!   second press; after the duration the conveyor thaws and its event is heard.
//! - `the_default_answers_for_an_offerer_that_leaves_it_out`: `is_frozen` through
//!   the trait, nearest first whoever offers.
//! - `a_live_edit_to_an_offerer_reaches_the_next_cast`: the belt mod reloads alone.
//! - `a_nova_with_no_offerer_loaded_finds_nothing`: the session without the belt.
//! - `an_offerer_that_crashes_undoes_the_cast`: the caster's run is undone and the
//!   problem is the offerer's.
//! - `the_cost_of_a_call_across_mods`: fuel and times, printed for the report.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack, reload, repo};

const NOVA_MOD: &str = "patina-nova";
const BELT_MOD: &str = "patina-belt";
const PACK: &str = "patina-e2e-frost";
const NOVA: &str = "patina-nova:nova";
const CENSUS: &str = "patina-nova:census";
const BARE: &str = "patina-nova:bare";
const COOLDOWN: &str = "patina-nova:cooldown";
const PUDDLE_PUBLIC: &str = "patina-nova:puddle--public";
const CENSUS_PUBLIC: &str = "patina-nova:census--public";
const CONVEYOR_PUBLIC: &str = "patina-belt:conveyor--public";
const CRATE_PUBLIC: &str = "patina-belt:crate--public";
const LOG_PUBLIC: &str = "patina-belt:belt_log--public";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

/// An archetype of the test's pack: a place and the parts named.
fn archetype(name: &str, parts: &[&str]) -> (String, String) {
    let mut listed = String::new();
    for p in parts {
        listed.push_str(&format!("        \"{p}\": (),\n"));
    }
    (
        format!("data/archetypes/{name}.ron"),
        format!(
            "Archetype(id: \"{PACK}:{name}\", persistence: External,\n    components: {{\n        \"manifold-sim:position\": (),\n{listed}    }})\n"
        ),
    )
}

/// What a rig is made with.
#[derive(Default)]
struct With<'a> {
    /// Leave the belt mod out of the session.
    no_belt: bool,
    /// One more script in the test's copy of the belt mod (its file name and text),
    /// and an archetype `<name>` of the pack carrying the parts named.
    belt_script: Option<(&'a str, &'a str, &'a str, &'a [&'a str])>,
    /// One more script in the test's copy of the nova mod, and what the body
    /// carries for it.
    nova_script: Option<(&'a str, &'a str, &'a [&'a str])>,
    /// One more archetype of the pack, for that script: its name and parts.
    nova_archetype: Option<(&'a str, &'a [&'a str])>,
    /// Text put in place of the nova mod's `actions.ron`.
    actions: Option<&'a str>,
}

struct Rig {
    #[allow(dead_code)]
    nova: Session,
    belt: Option<Session>,
    server: Server,
    presser: Presser,
    /// The presser's body, and where it stands.
    body: u64,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

fn rig(with: With<'_>) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let standins = repo().join("tests/mods/base-standins");
    let nova_dir = tmp.path().join(NOVA_MOD);
    copy_sources(NOVA_MOD, &nova_dir);
    let mut carried = vec![
        "patina-nova:frost_nova",
        "patina-nova:frost_nova--settings",
        "patina-nova:cooldown",
        "patina-nova:cooldown--settings",
        "patina-nova:census",
        "patina-nova:census--public",
        "patina-nova:census--settings",
        "patina-nova:bare",
    ];
    if let Some((name, text, parts)) = with.nova_script {
        std::fs::write(nova_dir.join("scripts").join(name), text).unwrap();
        carried.extend(parts);
    }
    if let Some(actions) = with.actions {
        std::fs::write(nova_dir.join("data/declarations/actions.ron"), actions).unwrap();
    }
    let mut nova = Session::open(&nova_dir, std::slice::from_ref(&standins));
    let built = nova
        .build()
        .unwrap_or_else(|e| panic!("the nova compiles: {e:#?}"));
    eprintln!(
        "a full build of patina-nova took {} ms; the component is {} bytes",
        built.took.as_millis(),
        built.size
    );

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &carried, true);
    let mut archetypes = vec![archetype(
        "puddle",
        &["patina-nova:puddle", "patina-nova:puddle--public"],
    )];
    if let Some((name, parts)) = with.nova_archetype {
        archetypes.push(archetype(name, parts));
    }
    let belt_dir = tmp.path().join(BELT_MOD);
    let belt = if with.no_belt {
        None
    } else {
        copy_sources(BELT_MOD, &belt_dir);
        archetypes.push(archetype(
            "conveyor",
            &[
                "patina-belt:conveyor",
                "patina-belt:conveyor--public",
                "patina-belt:belt_log",
                "patina-belt:belt_log--public",
            ],
        ));
        archetypes.push(archetype(
            "crate",
            &["patina-belt:crate", "patina-belt:crate--public"],
        ));
        if let Some((file, text, name, parts)) = with.belt_script {
            std::fs::write(belt_dir.join("scripts").join(file), text).unwrap();
            archetypes.push(archetype(name, parts));
        }
        let mut belt = Session::open(&belt_dir, std::slice::from_ref(&standins));
        let built = belt
            .build()
            .unwrap_or_else(|e| panic!("the belt compiles: {e:#?}"));
        eprintln!(
            "a full build of patina-belt took {} ms; the component is {} bytes",
            built.took.as_millis(),
            built.size
        );
        Some(belt)
    };
    for (rel, text) in &archetypes {
        support::write(&players, rel, text);
    }

    let mut test = ModTest::at(&nova_dir).with_dev_mod(&standins);
    if belt.is_some() {
        test = test.with_dev_mod(&belt_dir);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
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
    Rig {
        nova,
        belt,
        server,
        presser,
        body,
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

    /// Spawn the pack's `name`, `x` metres to the caster's side and `z` ahead.
    fn put(&mut self, name: &str, x: f32, z: f32) -> u64 {
        let e = support::spawn(
            &mut self.server,
            &format!("{PACK}:{name}"),
            self.at + glam::Vec3::new(x, 0.0, z),
        );
        self.step(2);
        e
    }

    /// Press `key` and let go; step until the server has answered the press and
    /// its handler, a tick later, has run.
    fn press(&mut self, key: &str) {
        self.presser.press(key).unwrap();
        self.presser.idle();
        support::until_answered(&mut self.server, &mut self.presser, &mut []);
        self.step(4);
    }

    fn ints(&mut self, entity: u64, key: &str) -> Vec<i64> {
        ints(&support::part(&mut self.server, entity, key))
    }

    fn byte(&mut self, entity: u64, key: &str) -> u8 {
        support::part(&mut self.server, entity, key)[0]
    }

    /// The puddle's `freezes` and whether it is iced.
    fn puddle(&mut self, puddle: u64) -> (i64, bool) {
        let bytes = support::part(&mut self.server, puddle, PUDDLE_PUBLIC);
        let mut at = 0;
        let freezes = support::int_at(&bytes, &mut at);
        (freezes, bytes[at] == 1)
    }

    /// Whether the caster's body holds a running recharge at its next input tick.
    fn recharging(&mut self) -> bool {
        let (body, next) = (self.body, self.presser.next_input_tick());
        self.server
            .with_world(move |world| {
                let e = manifold_ecs::Entity::from_bits(body).unwrap().0;
                let key = manifold_gameplay::reaction::CooldownKey::of(COOLDOWN);
                world
                    .hecs_ref()
                    .get::<&manifold_ecs::Tracked<manifold_gameplay::reaction::ReactionCooldowns>>(
                        e,
                    )
                    .ok()
                    .and_then(|c| c.get().get(key))
                    .is_some_and(|c| c.running(next))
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
fn a_nova_freezes_what_any_mod_offers() {
    let mut r = rig(With::default());
    // Around the caster: a puddle of the caster's own mod, a conveyor and a crate
    // of a mod it has never heard of, and a conveyor out of range (the radius is
    // 6 m).
    let puddle = r.put("puddle", 1.0, 0.0);
    let conveyor = r.put("conveyor", 0.0, 2.0);
    let crate_ = r.put("crate", -3.0, 0.0);
    let far = r.put("conveyor", 9.0, 0.0);
    assert_eq!(r.puddle(puddle), (0, false));
    assert!(!r.recharging());

    // The press is the server's: the player's machine only relays the key, and
    // nothing it predicted is taken back.
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (1, true), "the caster's own mod's puddle");
    assert_eq!(
        r.byte(conveyor, CONVEYOR_PUBLIC),
        1,
        "another mod's conveyor"
    );
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [1], "another mod's crate");
    assert_eq!(r.byte(far, CONVEYOR_PUBLIC), 0, "out of range");
    assert!(r.recharging(), "the recharge started on the caster's body");
    r.no_problems();

    // At once again: the recharge refuses it, and nothing is asked to freeze.
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (1, true));
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [1]);

    // The duration is 5 s: the conveyor's own task thaws it and raises the
    // trait's event, which the belt mod's log hears.
    assert_eq!(r.ints(conveyor, LOG_PUBLIC), [0]);
    let rate = support::tick_rate(&mut r.server);
    r.step(5 * rate + 10);
    assert_eq!(r.byte(conveyor, CONVEYOR_PUBLIC), 0, "thawed");
    assert_eq!(
        r.ints(conveyor, LOG_PUBLIC),
        [1],
        "and its `thawed` was heard"
    );
    assert_eq!(r.ints(far, LOG_PUBLIC), [0]);

    // The recharge has run out: a second cast.
    assert!(!r.recharging());
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (2, true));
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [2]);
    assert_eq!(r.byte(conveyor, CONVEYOR_PUBLIC), 1);

    // A key heard on the server by a component with no setting and no synced var.
    assert_eq!(r.ints(r.body, "patina-nova:bare"), [0]);
    r.press(BARE);
    assert_eq!(r.ints(r.body, "patina-nova:bare"), [1]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn the_default_answers_for_an_offerer_that_leaves_it_out() {
    let mut r = rig(With::default());
    // Nearest first, whoever offers: a crate, a puddle, a conveyor, a crate.
    r.put("crate", 0.5, 0.0);
    r.put("puddle", 0.0, 1.5);
    r.put("conveyor", -2.5, 0.0);
    r.put("crate", 0.0, -4.0);
    r.put("puddle", 0.0, 12.0);

    // Before a cast: four things in range, none frozen.
    r.press(CENSUS);
    assert_eq!(
        r.ints(r.body, CENSUS_PUBLIC),
        [4, 0, 0],
        "seen, frozen, out of order"
    );
    // After one: the puddle and the conveyor answer with their own `is_frozen`,
    // the crates with the trait's default, which is false.
    r.press(NOVA);
    r.press(CENSUS);
    assert_eq!(r.ints(r.body, CENSUS_PUBLIC), [4, 2, 0]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_live_edit_to_an_offerer_reaches_the_next_cast() {
    let mut r = rig(With::default());
    let crate_ = r.put("crate", 2.0, 0.0);
    r.press(NOVA);
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [1]);

    // Save: the crate counts a chill as ten. The belt mod reloads; the caster's
    // mod, which calls it through the trait, does not.
    let nova_code = reload::code_of(&mut r.server, NOVA_MOD);
    let belt = r.belt.as_mut().unwrap();
    let text = belt.file("crate.pta");
    let edited = text.replace("chills += 1", "chills += 10");
    assert_ne!(text, edited);
    let saved = belt.save("crate.pta", &edited).expect("it compiles");
    let presser = &mut r.presser;
    let (answer, watch) = reload::answer(&mut r.server, BELT_MOD, |s| {
        s.step_with_pressers(&mut [], &mut [presser], 1).unwrap();
    });
    assert_eq!(answer, reload::Answer::Reloaded);
    assert_eq!(
        reload::code_of(&mut r.server, NOVA_MOD),
        nova_code,
        "the caster's mod runs the code it had"
    );
    eprintln!(
        "an edit to an offered body built in {} ms; the watch saw it {} ms later",
        saved.took.as_millis(),
        watch.as_millis()
    );

    // The recharge (a second), then the next cast runs the new body.
    let rate = support::tick_rate(&mut r.server);
    r.step(rate + 10);
    r.press(NOVA);
    assert_eq!(
        r.ints(crate_, CRATE_PUBLIC),
        [11],
        "the new body, the count kept"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_nova_with_no_offerer_loaded_finds_nothing() {
    let mut r = rig(With {
        no_belt: true,
        ..Default::default()
    });
    // Nothing near that offers: the cast finds nothing, and that is no problem.
    r.press(NOVA);
    assert!(r.recharging(), "the cast ran");
    r.no_problems();
    // Its own mod's puddle is found without any other mod.
    let puddle = r.put("puddle", 1.0, 0.0);
    let rate = support::tick_rate(&mut r.server);
    r.step(rate + 10);
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (1, true));
    r.press(CENSUS);
    assert_eq!(r.ints(r.body, CENSUS_PUBLIC), [1, 1, 0]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// An offerer whose `freeze` fails: `%` by zero.
const BRITTLE: &str = "// Test-only: an offerer whose `freeze` fails.
component Brittle: Freezable {
    sync var cracks = 0

    fn freeze(duration: time) {
        let none = cracks - cracks
        cracks = 1 % none
    }
}
";

#[test]
fn an_offerer_that_crashes_undoes_the_cast() {
    let mut r = rig(With {
        belt_script: Some((
            "brittle.pta",
            BRITTLE,
            "brittle",
            &["patina-belt:brittle", "patina-belt:brittle--public"],
        )),
        ..Default::default()
    });
    // The puddle is nearer, so it is asked first; the brittle thing then fails.
    let puddle = r.put("puddle", 1.0, 0.0);
    let brittle = r.put("brittle", 0.0, 2.0);
    r.press(NOVA);
    // The caster's whole run is undone: the puddle it froze first, and the
    // recharge it started.
    assert_eq!(r.puddle(puddle), (0, false), "undone with the cast");
    assert!(!r.recharging(), "the recharge is undone with the cast");
    assert_eq!(r.ints(brittle, "patina-belt:brittle--public"), [0]);
    let problems = support::problems(&mut r.server);
    for p in &problems {
        eprintln!("{}", p.notice());
    }
    assert!(!problems.is_empty(), "the failure is a script problem");
    let theirs: Vec<_> = problems.iter().filter(|p| p.module == BELT_MOD).collect();
    assert_eq!(
        theirs.len(),
        1,
        "one problem of the offerer's: {problems:#?}"
    );
    assert!(theirs[0].reason.contains("by zero"), "{}", theirs[0].reason);
    let at = theirs[0].primary_position().expect("a source position");
    assert_eq!(
        (at.path.as_str(), at.line),
        (
            "scripts/brittle.pta",
            support::line_of(BRITTLE, "cracks = 1 % none")
        )
    );

    // Without the brittle thing the next cast goes through.
    support::place(
        &mut r.server,
        brittle,
        r.at + glam::Vec3::new(0.0, 0.0, 40.0),
    );
    r.step(4);
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (1, true));
    r.server.shutdown().unwrap();
}

/// Test-only: five handlers, each on a key of its own and each a loop over what
/// is near. Two are the
/// loops alone (over a component of the mod, and through the trait); the others
/// make one call a turn: a function of the handler's own component, a function of
/// the other entity's component, and the trait's function on the thing.
const BENCH: &str = "component Pool: Freezable {
    sync var freezes = 0

    pub fn freeze(duration: time) {
        freezes += 1
    }
}

component BenchLoop {
    var n = 0

    on press(@patina-nova:bench_loop) {
        for p in world.all(Pool, within: 6m, of: entity.position) {
            n += 1
        }
    }
}

component BenchStatic {
    var n = 0

    fn bump() {
        n += 1
    }

    on press(@patina-nova:bench_static) {
        for p in world.all(Pool, within: 6m, of: entity.position) {
            bump()
        }
    }
}

component BenchRemote {
    var n = 0

    on press(@patina-nova:bench_remote) {
        for p in world.all(Pool, within: 6m, of: entity.position) {
            n += 1
            p.Pool.freeze(1s)
        }
    }
}

component BenchTraitLoop {
    var n = 0

    on press(@patina-nova:bench_trait_loop) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            n += 1
        }
    }
}

component BenchTrait {
    var n = 0

    on press(@patina-nova:bench_trait) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            n += 1
            thing.freeze(1s)
        }
    }
}
";

/// How many things each loop of [`BENCH`] meets.
const CALLS: usize = 2000;

/// A mod's rows of the server's cost ledger (`/scripts cost`): each entry's name,
/// calls, fuel, own fuel and wall time in microseconds.
fn costs(server: &mut Server, module: &'static str) -> Vec<(String, u64, u64, u64, u64)> {
    server
        .with_world(move |world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(module))
                .iter()
                .map(|r| {
                    (
                        r.name.to_string(),
                        u64::from(r.stats.calls),
                        r.stats.fuel,
                        r.stats.self_fuel,
                        r.stats.wall_us,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
}

/// The five keys of [`BENCH`], in the order the test presses them.
const BENCH_KEYS: [&str; 5] = [
    "bench_loop",
    "bench_static",
    "bench_remote",
    "bench_trait_loop",
    "bench_trait",
];

/// What a call costs by its kind, from the server's own ledger (`/scripts cost`).
/// Each handler of [`BENCH`] runs once over [`CALLS`] things, of the caster's own
/// mod (pools) and then of another mod (crates): a loop with a call less the same
/// loop without is that many calls. Printed for the report; the engine is at its
/// `dev` profile here, so the times are upper bounds.
#[test]
fn the_cost_of_a_call_across_mods() {
    let actions = std::fs::read_to_string(
        repo().join("tests/mods/patina-nova/data/declarations/actions.ron"),
    )
    .unwrap();
    let nova = actions
        .find("    (\n        key: \"patina-nova:nova\"")
        .expect("the nova's action");
    let end = nova + actions[nova..].find("    ),\n").unwrap() + "    ),\n".len();
    let mut more = String::new();
    for (i, key) in BENCH_KEYS.iter().enumerate() {
        more.push_str(
            &actions[nova..end]
                .replace("patina-nova:nova", &format!("patina-nova:{key}"))
                .replace("KeyG", &format!("Digit{}", i + 1)),
        );
    }
    let actions = format!("{}{more}{}", &actions[..end], &actions[end..]);
    let parts: Vec<String> = BENCH_KEYS
        .iter()
        .map(|k| format!("patina-nova:{k}"))
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    // The entity system's row of a mod, and a called function's: fuel and time.
    let row = |server: &mut Server, module: &'static str, name: &str| -> (u64, u64, u64) {
        costs(server, module)
            .into_iter()
            .find(|(n, ..)| n == name)
            .map_or((0, 0, 0), |(_, calls, fuel, _, wall)| (calls, fuel, wall))
    };
    let n = CALLS as f64;
    for thing in ["pool", "crate"] {
        let mut r = rig(With {
            nova_script: Some(("bench.pta", BENCH, &parts)),
            nova_archetype: Some(("pool", &["patina-nova:pool", "patina-nova:pool--public"])),
            actions: Some(&actions),
            ..Default::default()
        });
        let mut last = 0;
        for _ in 0..CALLS {
            last = support::spawn(
                &mut r.server,
                &format!("{PACK}:{thing}"),
                r.at + glam::Vec3::new(2.0, 0.0, 0.0),
            );
        }
        r.step(10);
        // Each press: what the caster's handlers took, and what the belt's offered
        // function took of it.
        let mut took: Vec<(u64, u64, u64, u64)> = Vec::new();
        for key in BENCH_KEYS {
            let before = (
                row(&mut r.server, NOVA_MOD, "entity_events"),
                row(&mut r.server, BELT_MOD, "call patina-belt::Crate.freeze"),
            );
            r.press(&format!("patina-nova:{key}"));
            let after = (
                row(&mut r.server, NOVA_MOD, "entity_events"),
                row(&mut r.server, BELT_MOD, "call patina-belt::Crate.freeze"),
            );
            assert_eq!(after.0.0, before.0.0 + 1, "`{key}` ran once");
            took.push((
                after.0.1 - before.0.1,
                after.0.2 - before.0.2,
                after.1.1 - before.1.1,
                after.1.2 - before.1.2,
            ));
            eprintln!(
                "{CALLS} of `{thing}`, `{key}`: the caster's handler {} fuel, {} us; the belt's `Crate.freeze` {} calls, {} fuel, {} us",
                took.last().unwrap().0,
                took.last().unwrap().1,
                after.1.0 - before.1.0,
                took.last().unwrap().2,
                took.last().unwrap().3,
            );
        }
        r.no_problems();
        let per = |with: usize, without: usize| {
            (
                (took[with].0 as f64 - took[without].0 as f64) / n,
                (took[with].1 as f64 - took[without].1 as f64) / n,
            )
        };
        if thing == "pool" {
            assert_eq!(r.ints(last, "patina-nova:pool--public"), [2]);
            let (plain, remote, switch) = (per(1, 0), per(2, 0), per(4, 3));
            eprintln!(
                "one call, in the caster's own mod: a function of its own component {:.0} fuel, {:.2} us; onto another entity's component {:.0} fuel, {:.2} us; through the trait to a thing of its own mod {:.0} fuel, {:.2} us ({:.2} times the call onto another entity's component in fuel; the budget is 2)",
                plain.0,
                plain.1,
                remote.0,
                remote.1,
                switch.0,
                switch.1,
                switch.0 / remote.0,
            );
        } else {
            assert_eq!(r.ints(last, CRATE_PUBLIC), [1]);
            let across = per(4, 3);
            eprintln!(
                "one call across mods: the caller's side {:.0} fuel, the offerer's side {:.0} fuel; {:.2} us in all, of which {:.2} us in the offerer's function (the ceiling is 50 us with the host at `dev`)",
                across.0,
                took[4].2 as f64 / n,
                across.1,
                took[4].3 as f64 / n,
            );
        }
        r.server.shutdown().unwrap();
    }
}
