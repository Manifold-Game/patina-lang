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
//! - `mods_built_against_different_versions_of_a_trait_are_told`: the belt built
//!   against another shape of the trait than the nova: the engine says so once, by
//!   name; the nova finds none of the belt's things and still its own; rebuilt
//!   against the same shape and reloaded, the belt is found and nothing is said
//!   again.
//! - `a_shipped_build_fails_with_its_lines`: both mods built with `--ship` (no
//!   names): a trap and a run out of fuel are each a problem with file and line.
//! - `the_cost_of_a_call_across_mods`: fuel and times by the kind of call, held to
//!   the budgets set for them.
//! - `the_base_librarys_freezable_is_the_trait_both_mods_share`: the trait from the
//!   base library itself (base-logic's `scripts/freezable.pta`, `base::Freezable`),
//!   the stand-ins without their copy: the cast freezes another mod's things as
//!   with the stand-in (base-lib-1, step 3).

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_packs, copy_sources, ints, player_pack, reload, repo};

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
    /// Build both mods as they are shipped (`patina build --ship`).
    ship: bool,
    /// Build the belt against this text of the base stand-ins' `freezable.pta`,
    /// not the one the nova is built against and the session loads.
    belt_trait: Option<&'a str>,
    /// The trait from the base library's base-logic: both mods depend on it, and the
    /// stand-ins (still the nova's sound) lose their copy [base-lib-1, step 3].
    base_logic: bool,
}

/// `dir`'s `mod.toml` with `dep` added to its `[deps]`.
fn add_dep(dir: &std::path::Path, dep: &str) {
    let path = dir.join("mod.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("[deps]\n"),
        "{} has a [deps] table",
        path.display()
    );
    let text = text.replacen("[deps]\n", &format!("[deps]\n{dep} = \"^0.1\"\n"), 1);
    std::fs::write(path, text).unwrap();
}

struct Rig {
    #[allow(dead_code)]
    nova: Session,
    belt: Option<Session>,
    /// The copy of the base stand-ins the belt was built against, when it is not
    /// the session's own ([`With::belt_trait`]).
    belt_standins: Option<std::path::PathBuf>,
    server: Server,
    presser: Presser,
    /// The presser's body, and where it stands.
    body: u64,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

fn rig(with: With<'_>) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let mut standins = repo().join("tests/mods/base-standins");
    // The base library's trait: base-logic, with the packs it needs (base-use since
    // base-logic holds code), and the stand-ins without theirs.
    let base_logic = with.base_logic.then(|| {
        let own = tmp.path().join("base-standins");
        copy_sources("base-standins", &own);
        std::fs::remove_file(own.join("scripts/freezable.pta")).unwrap();
        standins = own;
        base_packs(&["base-logic"])
    });
    let deps: Vec<std::path::PathBuf> = std::iter::once(standins.clone())
        .chain(base_logic.iter().flatten().cloned())
        .collect();
    let nova_dir = tmp.path().join(NOVA_MOD);
    copy_sources(NOVA_MOD, &nova_dir);
    if base_logic.is_some() {
        add_dep(&nova_dir, "base-logic");
    }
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
    let mut nova = Session::open(&nova_dir, &deps);
    nova.driver.ship = with.ship;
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
    let mut belt_standins = None;
    let belt = if with.no_belt {
        None
    } else {
        copy_sources(BELT_MOD, &belt_dir);
        if base_logic.is_some() {
            add_dep(&belt_dir, "base-logic");
        }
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
        // The belt's own copy of the base stand-ins, when it is built against
        // another text of the trait than the one the session loads.
        if let Some(text) = with.belt_trait {
            let own = tmp.path().join("base-standins-as-the-belt-has-it");
            copy_sources("base-standins", &own);
            std::fs::write(own.join("scripts/freezable.pta"), text).unwrap();
            belt_standins = Some(own);
        }
        let belt_deps: Vec<std::path::PathBuf> = match &belt_standins {
            Some(own) => vec![own.clone()],
            None => deps.clone(),
        };
        let mut belt = Session::open(&belt_dir, &belt_deps);
        belt.driver.ship = with.ship;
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
    for dir in base_logic.iter().flatten() {
        test = test.with_dev_mod(dir);
    }
    if belt.is_some() {
        test = test.with_dev_mod(&belt_dir);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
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
        belt_standins,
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

/// The trait from the base library itself: base-logic declares `base::Freezable`, the
/// key and shape the stand-in had (K1), and both mods build against it and find each
/// other's things through it [base-lib-1, step 3]. The engine owns the declaration for
/// base-logic under its declared namespace (bulk-14), so nothing is said.
#[test]
fn the_base_librarys_freezable_is_the_trait_both_mods_share() {
    let mut r = rig(With {
        base_logic: true,
        ..With::default()
    });
    let puddle = r.put("puddle", 1.0, 0.0);
    let conveyor = r.put("conveyor", 0.0, 2.0);
    let crate_ = r.put("crate", -3.0, 0.0);
    let far = r.put("conveyor", 9.0, 0.0);
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (1, true), "the caster's own mod's puddle");
    assert_eq!(
        r.byte(conveyor, CONVEYOR_PUBLIC),
        1,
        "another mod's conveyor"
    );
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [1], "another mod's crate");
    assert_eq!(r.byte(far, CONVEYOR_PUBLIC), 0, "out of range");
    // The trait's event, raised by the belt and heard by its log.
    let rate = support::tick_rate(&mut r.server);
    r.step(5 * rate + 10);
    assert_eq!(r.byte(conveyor, CONVEYOR_PUBLIC), 0, "thawed");
    assert_eq!(
        r.ints(conveyor, LOG_PUBLIC),
        [1],
        "and its `thawed` was heard"
    );
    // base-logic's traits (Freezable, Burnable and Powered) are its own: no problem.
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

/// Two mods built against different shapes of one trait do not find each other,
/// and the engine tells the creator once, by name. The belt is built against a
/// `Freezable` with one more function than the nova's (the base library moved on
/// under one of them); the trait's own mod is a data pack and declares nothing, so
/// the engine compares who offers with who asks.
///
/// - At load: one problem for each of the belt's offering components, on the
///   belt, in the engine's words.
/// - A cast finds none of the belt's things and still the nova's own puddle, and
///   is no problem itself: a thing built against another shape is not found, never
///   called with the wrong bytes.
/// - The belt rebuilt against the nova's shape and reloaded: nothing is said
///   again, and the next cast finds its things.
#[test]
fn mods_built_against_different_versions_of_a_trait_are_told() {
    let trait_text =
        std::fs::read_to_string(repo().join("tests/mods/base-standins/scripts/freezable.pta"))
            .unwrap();
    let newer = trait_text.replace(
        "    event thawed()",
        "    fn warmth() -> int => 0          // one more function: another shape\n    event thawed()",
    );
    assert_ne!(newer, trait_text);
    let mut r = rig(With {
        belt_trait: Some(&newer),
        ..Default::default()
    });
    let puddle = r.put("puddle", 1.0, 0.0);
    let conveyor = r.put("conveyor", 0.0, 2.0);
    let crate_ = r.put("crate", -3.0, 0.0);

    // Told at load, before anything is cast: who offers, who will not find it, and
    // what to do.
    let told = |server: &mut Server| -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = support::problems(server)
            .iter()
            .map(|p| (p.module.to_string(), p.reason.clone()))
            .collect();
        all.sort();
        all
    };
    let at_load = told(&mut r.server);
    for (module, reason) in &at_load {
        eprintln!("{module}: {reason}");
    }
    let said = |component: &str| {
        (
            BELT_MOD.to_string(),
            format!(
                "`patina-belt:{component}` and `patina-nova` were built against different versions of `base` `Freezable`, so `patina-nova` won't find it. Rebuild both against the same `base`."
            ),
        )
    };
    assert_eq!(at_load, [said("conveyor"), said("crate")]);

    // The cast: the nova's own puddle, and nothing of the belt's.
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (1, true), "its own mod's puddle is found");
    assert_eq!(
        r.byte(conveyor, CONVEYOR_PUBLIC),
        0,
        "the conveyor is not found"
    );
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [0], "nor the crate");
    assert_eq!(
        told(&mut r.server),
        at_load,
        "the cast is no problem itself"
    );
    // The player's machine loads the same two mods and is told the same, once
    // for each component; nothing it predicted was taken back or differed.
    let on_presser = |presser: &mut Presser| -> Vec<(String, String)> {
        assert!(presser.take_undone().is_empty() && presser.divergences().is_empty());
        let mut all: Vec<(String, String)> = presser
            .local_problems()
            .iter()
            .map(|p| (p.module.to_string(), p.reason.clone()))
            .collect();
        all.sort();
        all
    };
    assert_eq!(on_presser(&mut r.presser), at_load);

    // The belt rebuilt against the shape the nova was built against, and reloaded.
    std::fs::write(
        r.belt_standins
            .as_ref()
            .unwrap()
            .join("scripts/freezable.pta"),
        &trait_text,
    )
    .unwrap();
    r.belt.as_mut().unwrap().build().expect("it compiles");
    let presser = &mut r.presser;
    let (answer, _) = reload::answer(&mut r.server, BELT_MOD, |s| {
        s.step_with_pressers(&mut [], &mut [presser], 1).unwrap();
    });
    assert_eq!(answer, reload::Answer::Reloaded);
    assert_eq!(
        told(&mut r.server),
        at_load,
        "nothing is said again, and nothing new"
    );
    // The recharge, then the next cast finds the belt's things.
    let rate = support::tick_rate(&mut r.server);
    r.step(rate + 10);
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (2, true));
    assert_eq!(
        r.byte(conveyor, CONVEYOR_PUBLIC),
        1,
        "the conveyor is found"
    );
    assert_eq!(r.ints(crate_, CRATE_PUBLIC), [1], "and the crate");
    assert_eq!(told(&mut r.server), at_load);
    assert_eq!(
        on_presser(&mut r.presser),
        at_load,
        "nor on the player's machine"
    );
    r.server.shutdown().unwrap();
}

/// Two offerers that fail, in one script: one divides by zero, one never ends.
const FAILING: &str = "// Test-only: offerers whose `freeze` fails.
component Brittle: Freezable {
    sync var cracks = 0

    fn freeze(duration: time) {
        let none = cracks - cracks
        cracks = 1 % none
    }
}

component Glutton: Freezable {
    sync var spins = 0

    fn freeze(duration: time) {
        while spins >= 0 {
            spins += 1
        }
    }
}
";

// (The glutton's loop was `while true` until rung 9, which refuses a loop that
// nothing in it can end. This one could end, as far as the checker can tell: it
// would at the largest int, long after the run's fuel is spent.)
/// The question a shipped build leaves open: with no `name` section and no
/// `component-name`, does a failure still say where it was? Both mods are built
/// as `patina build --ship` writes them and run on the native host: a trap in an
/// offerer and a run that never ends are each a script problem of the offerer's,
/// at the file and line of the statement, and the cast is undone both times.
#[test]
fn a_shipped_build_fails_with_its_lines() {
    let mut r = rig(With {
        belt_script: Some((
            "failing.pta",
            FAILING,
            "brittle",
            &["patina-belt:brittle", "patina-belt:brittle--public"],
        )),
        nova_archetype: Some((
            "glutton",
            &["patina-belt:glutton", "patina-belt:glutton--public"],
        )),
        ship: true,
        ..Default::default()
    });
    for (path, mod_id) in [
        (r.nova.component(), NOVA_MOD),
        (r.belt.as_ref().unwrap().component(), BELT_MOD),
    ] {
        let bytes = std::fs::read(path).unwrap();
        let named = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        assert!(
            !named(b"component-name") && named(b"manifold.debug"),
            "`{mod_id}` is a shipped build"
        );
    }
    let puddle = r.put("puddle", 1.0, 0.0);
    let brittle = r.put("brittle", 0.0, 2.0);
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (0, false), "undone with the cast");
    let problems = support::problems(&mut r.server);
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert_eq!(problems[0].module, BELT_MOD);
    assert!(
        problems[0].reason.contains("by zero"),
        "{}",
        problems[0].reason
    );
    let at = problems[0].primary_position().expect("a source position");
    assert_eq!(
        (at.path.as_str(), at.line),
        (
            "scripts/failing.pta",
            support::line_of(FAILING, "cracks = 1 % none")
        )
    );
    eprintln!("a shipped build's trap: {}", problems[0].notice());

    // The brittle thing out of the way; one that never ends in its place.
    support::place(
        &mut r.server,
        brittle,
        r.at + glam::Vec3::new(0.0, 0.0, 40.0),
    );
    r.put("glutton", 0.0, 2.0);
    r.press(NOVA);
    assert_eq!(r.puddle(puddle), (0, false), "undone again");
    let problems = support::problems(&mut r.server);
    for p in &problems {
        eprintln!("a shipped build's problem: {}", p.notice());
    }
    let spent: Vec<_> = problems
        .iter()
        .filter(|p| p.reason.contains("fuel"))
        .collect();
    assert_eq!(spent.len(), 1, "one run out of fuel: {problems:#?}");
    assert_eq!(spent[0].module, BELT_MOD);
    let at = spent[0].primary_position().expect("a source position");
    assert_eq!(at.path.as_str(), "scripts/failing.pta");
    let (from, to) = (
        support::line_of(FAILING, "while spins >= 0"),
        support::line_of(FAILING, "spins += 1") + 1,
    );
    assert!(
        (from..=to).contains(&at.line),
        "in the loop (lines {from} to {to}): line {}",
        at.line
    );
    r.server.shutdown().unwrap();
}

/// A handler of the cost test: its component, what the component declares, what
/// the loop goes over, and what a turn of the loop does.
struct Bench {
    component: &'static str,
    declares: &'static str,
    over: &'static str,
    turn: &'static str,
}

const POOLS: &str = "world.all(Pool, within: 6m, of: entity.position)";
const THINGS: &str = "world.all(Freezable, within: 6m, of: entity.position)";

/// The cost test's handlers, each on a key of its own (the component's name in
/// snake case) and each a loop over what is near. Two are the loops alone, over a
/// component of the mod and through the trait; each of the others makes one call a
/// turn.
const BENCHES: [Bench; 10] = [
    Bench {
        component: "BenchLoop",
        declares: "",
        over: POOLS,
        turn: "",
    },
    // A function of the handler's own component.
    Bench {
        component: "BenchStatic",
        declares: "    var bumps = 0\n    fn bump() {\n        bumps += 1\n    }\n",
        over: POOLS,
        turn: "bump()",
    },
    // Onto another entity's component: the callee stores a var, only reads one,
    // or does nothing.
    Bench {
        component: "BenchRemote",
        declares: "",
        over: POOLS,
        turn: "p.Pool.freeze(1s)",
    },
    Bench {
        component: "BenchRead",
        declares: "",
        over: POOLS,
        turn: "p.Pool.peek()",
    },
    Bench {
        component: "BenchEmpty",
        declares: "",
        over: POOLS,
        turn: "p.Pool.idle()",
    },
    // The same store, from a caller that holds three writable parts, not one.
    Bench {
        component: "BenchWide",
        declares: "    needs side: Side\n    sync var m = 0\n",
        over: POOLS,
        turn: "p.Pool.freeze(1s)",
    },
    // The callee calls back onto the caller's entity.
    Bench {
        component: "BenchBack",
        declares: "    var heard = 0\n    pub fn note() {\n        heard += 1\n    }\n",
        over: POOLS,
        turn: "p.Pool.strike(entity)",
    },
    Bench {
        component: "BenchTraitLoop",
        declares: "",
        over: THINGS,
        turn: "",
    },
    Bench {
        component: "BenchTrait",
        declares: "",
        over: THINGS,
        turn: "p.freeze(1s)",
    },
    Bench {
        component: "BenchTraitRead",
        declares: "",
        over: THINGS,
        turn: "p.is_frozen()",
    },
];

fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The cost test's script: a `Pool` that offers the trait in the caster's own
/// mod, and the handlers of [`BENCHES`].
fn bench_script() -> String {
    let mut out = String::from(
        "// Test-only: what a call costs, by its kind.
component Pool: Freezable {
    sync var freezes = 0

    pub fn freeze(duration: time) {
        freezes += 1
    }

    fn is_frozen() -> bool => freezes > 0

    pub fn peek() {
        let seen = freezes
    }

    pub fn idle() { }

    pub fn strike(by: Entity with BenchBack) {
        by.BenchBack.note()
    }
}

component Side {
    var a = 0
}
",
    );
    for b in BENCHES {
        let turn = if b.turn.is_empty() {
            String::new()
        } else {
            format!("            {}\n", b.turn)
        };
        out.push_str(&format!(
            "\ncomponent {} {{\n    var n = 0\n{}\n    on press(@patina-nova:{}) {{\n        for p in {} {{\n            n += 1\n{turn}        }}\n    }}\n}}\n",
            b.component,
            b.declares,
            snake(b.component),
            b.over,
        ));
    }
    out
}

/// How many things each loop of the cost test meets.
const CALLS: usize = 2000;

/// A budget set for the follow-up to rung 8 (the orchestrator's, from the
/// measurements of its stage 0), held with a tenth of slack.
fn gate(what: &str, measured: f64, budget: f64) {
    eprintln!("gate: {what}: {measured:.0} (budget {budget:.0})");
    assert!(
        measured <= budget * 1.1,
        "{what}: {measured:.0} is over its budget of {budget:.0} by more than a tenth"
    );
}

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
                        r.stats.calls,
                        r.stats.fuel,
                        r.stats.self_fuel,
                        r.stats.wall_us,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap()
}

/// What a call costs by its kind, from the server's own ledger (`/scripts cost`).
/// Each handler of [`BENCHES`] runs once over [`CALLS`] things, of the caster's own
/// mod (pools) and then of another mod (crates): a loop with a call less the same
/// loop without is that many calls. Printed for the report, with the profile the
/// engine was built at (the test's own): at `dev` the host side is unoptimised and
/// the times are upper bounds.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_cost_of_a_call_across_mods() {
    let profile = if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    };
    let actions = std::fs::read_to_string(
        repo().join("tests/mods/patina-nova/data/declarations/actions.ron"),
    )
    .unwrap();
    let nova = actions
        .find("    (\n        key: \"patina-nova:nova\"")
        .expect("the nova's action");
    let end = nova + actions[nova..].find("    ),\n").unwrap() + "    ),\n".len();
    let mut more = String::new();
    for (b, letter) in BENCHES.iter().zip("QWERTYUIOP".chars()) {
        more.push_str(
            &actions[nova..end]
                .replace(
                    "patina-nova:nova",
                    &format!("patina-nova:{}", snake(b.component)),
                )
                .replace("KeyG", &format!("Key{letter}")),
        );
    }
    let actions = format!("{}{more}{}", &actions[..end], &actions[end..]);
    let mut parts: Vec<String> = BENCHES
        .iter()
        .map(|b| format!("patina-nova:{}", snake(b.component)))
        .collect();
    parts.push("patina-nova:bench_wide--public".into());
    parts.push("patina-nova:side".into());
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let script = bench_script();
    // What the rows whose names start with `prefix` hold in all: calls, fuel, time.
    let rows = |server: &mut Server, module: &'static str, prefix: &str| -> (u64, u64, u64) {
        costs(server, module)
            .into_iter()
            .filter(|(n, ..)| n.starts_with(prefix))
            .fold((0, 0, 0), |a, (_, calls, fuel, _, wall)| {
                (a.0 + calls, a.1 + fuel, a.2 + wall)
            })
    };
    let n = CALLS as f64;
    // The fuel of a call that stores, onto another entity's component, in the
    // mod as it is: what the same call in a larger mod is held to.
    let mut store_fuel = 0.0;
    // Pools, crates, then pools again in a mod with eighteen more components.
    for (thing, more) in [("pool", 0), ("crate", 0), ("pool", 18)] {
        let mut script = script.clone();
        for i in 0..more {
            script.push_str(&format!(
                "\ncomponent Pad{i} {{\n    sync var a = 0\n    var b = 0\n}}\n"
            ));
        }
        let mut r = rig(With {
            nova_script: Some(("bench.pta", &script, &parts)),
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
        // Each press: what the caster's handler took (fuel, time), and what the
        // belt's offered functions took of it (calls, fuel, time).
        let press = |r: &mut Rig, component: &str| -> [u64; 5] {
            let before = (
                rows(&mut r.server, NOVA_MOD, "entity_events"),
                rows(&mut r.server, BELT_MOD, "call patina-belt::Crate."),
            );
            r.press(&format!("patina-nova:{}", snake(component)));
            let after = (
                rows(&mut r.server, NOVA_MOD, "entity_events"),
                rows(&mut r.server, BELT_MOD, "call patina-belt::Crate."),
            );
            assert_eq!(after.0.0, before.0.0 + 1, "`{component}` ran once");
            [
                after.0.1 - before.0.1,
                after.0.2 - before.0.2,
                after.1.0 - before.1.0,
                after.1.1 - before.1.1,
                after.1.2 - before.1.2,
            ]
        };
        let mut took: Vec<(&str, [u64; 5])> = Vec::new();
        for b in BENCHES {
            let row = press(&mut r, b.component);
            eprintln!(
                "[{profile}] {CALLS} of `{thing}`, {}: the caster's handler {} fuel, {} us; the belt's functions {} calls, {} fuel, {} us",
                b.component, row[0], row[1], row[2], row[3], row[4],
            );
            took.push((b.component, row));
        }
        r.no_problems();
        let of = |name: &str| took.iter().find(|(c, _)| *c == name).unwrap().1;
        // One call: the handler with it, less the same loop without.
        let per = |with: &str, without: &str| {
            let (a, b) = (of(with), of(without));
            (
                (a[0] as f64 - b[0] as f64) / n,
                (a[1] as f64 - b[1] as f64) / n,
            )
        };
        if more > 0 {
            // A call's cost is its own, whatever else the mod holds.
            let (fuel, _) = per("BenchRemote", "BenchLoop");
            eprintln!(
                "[{profile}] one call onto another entity's component, in a mod with {more} more components: {fuel:.0} fuel ({store_fuel:.0} without them)"
            );
            assert!(
                (fuel - store_fuel).abs() <= store_fuel * 0.05,
                "a call's fuel does not depend on the size of the mod: {fuel:.0} against {store_fuel:.0}"
            );
        } else if thing == "pool" {
            assert_eq!(r.ints(last, "patina-nova:pool--public"), [3]);
            // The caller's own var, stored between two thousand calls onto other
            // entities: every one of its changes is there.
            assert_eq!(
                r.ints(r.body, "patina-nova:bench_remote"),
                [CALLS as i64],
                "the caller's count"
            );
            for (what, with, without) in [
                (
                    "a function of the handler's own component",
                    "BenchStatic",
                    "BenchLoop",
                ),
                (
                    "onto another entity's component, stores a var",
                    "BenchRemote",
                    "BenchLoop",
                ),
                ("the same, only reads", "BenchRead", "BenchLoop"),
                ("the same, an empty function", "BenchEmpty", "BenchLoop"),
                (
                    "stores, from a caller with three writable parts",
                    "BenchWide",
                    "BenchLoop",
                ),
                (
                    "the callee calls back onto the caller",
                    "BenchBack",
                    "BenchLoop",
                ),
                (
                    "through the trait to the mod's own thing, stores",
                    "BenchTrait",
                    "BenchTraitLoop",
                ),
                (
                    "through the trait to the mod's own thing, reads",
                    "BenchTraitRead",
                    "BenchTraitLoop",
                ),
            ] {
                let (fuel, us) = per(with, without);
                eprintln!("[{profile}] one call, {what}: {fuel:.0} fuel, {us:.2} us");
            }
            store_fuel = per("BenchRemote", "BenchLoop").0;
            gate(
                "a call on the handler's own component",
                per("BenchStatic", "BenchLoop").0,
                35.0,
            );
            gate(
                "a call onto another entity's component that stores",
                store_fuel,
                900.0,
            );
            gate(
                "the same, the callee only reads",
                per("BenchRead", "BenchLoop").0,
                750.0,
            );
            gate(
                "the same, an empty function",
                per("BenchEmpty", "BenchLoop").0,
                750.0,
            );
            gate(
                "the same store from a caller with three writable parts",
                per("BenchWide", "BenchLoop").0,
                900.0,
            );
            gate(
                "a callee that calls back onto the caller's entity",
                per("BenchBack", "BenchLoop").0,
                4753.0,
            );
            gate(
                "through the trait to the mod's own thing, stores",
                per("BenchTrait", "BenchTraitLoop").0,
                920.0,
            );
            gate(
                "through the trait to the mod's own thing, reads",
                per("BenchTraitRead", "BenchTraitLoop").0,
                770.0,
            );
            let (loop_fuel, loop_us) =
                (of("BenchLoop")[0] as f64 / n, of("BenchLoop")[1] as f64 / n);
            let (things_fuel, things_us) = (
                of("BenchTraitLoop")[0] as f64 / n,
                of("BenchTraitLoop")[1] as f64 / n,
            );
            eprintln!(
                "[{profile}] one turn of a loop with no call: over a component {loop_fuel:.0} fuel, {loop_us:.2} us; through the trait {things_fuel:.0} fuel, {things_us:.2} us"
            );
        } else {
            assert_eq!(r.ints(last, CRATE_PUBLIC), [1]);
            for (what, with) in [("stores", "BenchTrait"), ("reads", "BenchTraitRead")] {
                let (fuel, us) = per(with, "BenchTraitLoop");
                let theirs = of(with);
                assert_eq!(theirs[2] as usize, CALLS, "{with}: one call a crate");
                if what == "stores" {
                    // The engine adds the offerer's fuel to its caller's.
                    let offerers = theirs[3] as f64 / n;
                    gate("a call across mods, the offerer's side", offerers, 700.0);
                    gate(
                        "a call across mods, the caller's own side",
                        fuel - offerers,
                        800.0,
                    );
                    gate("a call across mods, in all", fuel, 1500.0);
                    // The time as [`support::WINDOWS`] windows (ENG-363): the pair
                    // just measured, and more pairs of the same two presses, close
                    // together in this rig (the engine's ledger keeps a rolling 600
                    // ticks); the median is held to the gate.
                    let mut windows = vec![us];
                    while windows.len() < support::WINDOWS {
                        let (a, b) = (press(&mut r, with), press(&mut r, "BenchTraitLoop"));
                        windows.push((a[1] as f64 - b[1] as f64) / n);
                    }
                    let us = support::median_of(&windows);
                    eprintln!(
                        "[{profile}] a call across mods, stores: {us:.2} us, the median of its windows {}",
                        support::spread(&windows, 2)
                    );
                    if profile == "release" {
                        assert!(
                            us <= 3.0,
                            "a call across mods at release: {us:.2} us (the median of its windows {}) is over 3",
                            support::spread(&windows, 2)
                        );
                    }
                }
                eprintln!(
                    "[{profile}] one call across mods, {what}: {fuel:.0} fuel in all, of which the offerer's side {:.0}; {us:.2} us in all, of which {:.2} us in the offerer's function",
                    theirs[3] as f64 / n,
                    theirs[4] as f64 / n,
                );
            }
        }
        r.server.shutdown().unwrap();
    }
}
