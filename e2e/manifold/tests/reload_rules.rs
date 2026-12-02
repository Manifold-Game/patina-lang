//! What the engine does with a save, against what the build said of it: the reload
//! check's sentences (`P0970`, `P0971`, `P0972`) pinned with the engine's own answer,
//! each on a live server.
//!
//! The build is the driver's (`support::Session`), so its warnings come from the shape
//! the folder's component carries, as in `patina watch`. The engine's answer is this
//! server's own state (`support::reload`): it runs the new code, or the code it had.
//!
//! - `changed_types_keep_or_reset_as_the_check_says` (R9b)
//! - `dropping_the_cooldown_is_refused_for_replication` (R9d)
//! - `a_script_deleted_and_restored_under_a_live_game` (R4, R9c)
//! - `d09_a_draft_carries_values_by_name_through_saves_a_restart_and_a_revert` (D09,
//!   the engine's E1)

mod support;

use std::path::{Path, PathBuf};

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload, repo};

struct Live {
    session: Session,
    server: Server,
    ada: Client,
    /// Ada's body.
    user: u64,
    at: glam::Vec3,
    /// What it was booted from: the mod's folder, `with`'s and the players' pack.
    from: (PathBuf, Vec<PathBuf>, PathBuf),
    _tmp: tempfile::TempDir,
}

/// `mod_id` built by the driver (its scripts may name `with`'s assets) and booted
/// with `with` (a folder of `tests/mods`) in a development session, one player whose
/// body carries `parts`.
fn live(mod_id: &str, with: &str, parts: &[&str], options: ServeOptions) -> Live {
    live_prepared(
        mod_id,
        &[repo().join("tests/mods").join(with)],
        parts,
        options,
        |_| {},
    )
}

/// [`live`], with the mods `with` and the test's copy of the mod changed by `prepare`
/// before it is built.
fn live_prepared(
    mod_id: &str,
    with: &[PathBuf],
    parts: &[&str],
    options: ServeOptions,
    prepare: impl FnOnce(&Path),
) -> Live {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(mod_id);
    copy_sources(mod_id, &dir);
    prepare(&dir);
    let with = with.to_vec();
    let mut session = Session::open(&dir, &with);
    session
        .build()
        .unwrap_or_else(|e| panic!("`{mod_id}` compiles: {e:#?}"));
    let players = tmp.path().join("patina-e2e-player");
    player_pack(&players, "patina-e2e-player", parts, false);
    if with.iter().any(|d| d.ends_with("base-player")) {
        support::players_on_base_player(&players);
    }
    let (server, ada, user, at) = boot(&dir, &with, &players, options);
    Live {
        session,
        server,
        ada,
        user,
        at,
        from: (dir, with, players),
        _tmp: tmp,
    }
}

/// A development session of the folder `dir` with `with` and the players' pack, and
/// ada in it: the server, her client, her body and where she stands.
fn boot(
    dir: &Path,
    with: &[PathBuf],
    players: &Path,
    options: ServeOptions,
) -> (Server, Client, u64, glam::Vec3) {
    let mut test = ModTest::at(dir);
    for d in with {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(players).boot().expect("the mod boots");
    let mut server = booted
        .serve_with(options.development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut user = None;
    for _ in 0..400 {
        user = support::body_of(&mut server, ada.player_id().unwrap());
        if user.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let user = user.expect("ada's body");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let at = support::position(&mut server, user);
    (server, ada, user, at)
}

impl Live {
    /// The server saves its world and stops; `between` runs; it starts again on the
    /// folder's component and its saved world, and ada joins again.
    fn restart(self, options: ServeOptions, between: impl FnOnce(&mut Session)) -> Live {
        let Live {
            mut session,
            server,
            ada,
            from,
            _tmp,
            ..
        } = self;
        ada.leave();
        server.shutdown().unwrap();
        between(&mut session);
        let (server, ada, user, at) = boot(&from.0, &from.1, &from.2, options);
        Live {
            session,
            server,
            ada,
            user,
            at,
            from,
            _tmp,
        }
    }

    fn step(&mut self, ticks: u32) {
        self.server.step_with(&mut [&mut self.ada], ticks).unwrap();
    }

    fn use_on(&mut self, target: u64) {
        support::use_entity(&mut self.server, self.user, target);
        self.step(2);
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }

    /// Save `scripts/<name>` with `edit` applied; the build's warnings.
    fn save(&mut self, name: &str, edit: impl Fn(String) -> String) -> Vec<String> {
        let before = self.session.file(name);
        let after = edit(before.clone());
        assert_ne!(after, before, "the edit changes the file");
        self.session
            .save(name, &after)
            .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"))
            .warnings
    }
}

/// R9b: a var's type changes under a live value. The build says what happens to the
/// value, and the engine does that. A use first moves every var off its declared
/// start, so a kept value and a reset one differ.
#[test]
fn changed_types_keep_or_reset_as_the_check_says() {
    const MOD_ID: &str = "patina-probes";
    const PUBLIC: &str = "patina-probes:shifty--public";
    let mut w = live(MOD_ID, "base-standins", &[], ServeOptions::default());
    let post = support::spawn(
        &mut w.server,
        "patina-probes:shifty_post",
        w.at + glam::Vec3::new(1.5, 0.0, 0.0),
    );
    w.step(2);
    w.use_on(post);
    // span 3.5 s (a float of seconds), mode calm (the first case), count 8.
    let mut used = 3.5f64.to_le_bytes().to_vec();
    used.extend([0, 16]);
    assert_eq!(support::part(&mut w.server, post, PUBLIC), used);

    // `time` to `float`: the engine's own conversion keeps the number, and the build
    // says so.
    let warnings = w.save("shifty.pta", |s| {
        s.replace("sync var span = 2.5s", "sync var span = 2.5")
            .replace("span += 1s", "span += 1.0")
    });
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(
        warnings[0].starts_with("scripts/shifty.pta:7:14 P0971 ")
            && warnings[0].contains("keeps its number"),
        "{warnings:#?}"
    );
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        used,
        "`span` kept its 3.5"
    );

    // `Mode` to `Mode?`: the case is kept, and the build has nothing to say.
    let warnings = w.save("shifty.pta", |s| {
        s.replace(
            "sync var mode = Mode.wild",
            "sync var mode: Mode? = Mode.wild",
        )
    });
    assert!(warnings.is_empty(), "{warnings:#?}");
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    let mut optional = 3.5f64.to_le_bytes().to_vec();
    optional.extend([1, 0, 16]);
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        optional,
        "`mode` is some(calm): the case it held, not its declared start (wild)"
    );

    // `int` to `string`: nothing carries a count into a text, so the value starts
    // again, and the build says so.
    let warnings = w.save("shifty.pta", |s| {
        s.replace("sync var count = 7", "sync var count = \"seven\"")
            .replace("count += 1", "count = \"eight\"")
    });
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(
        warnings[0].starts_with("scripts/shifty.pta:9:14 P0971 "),
        "{warnings:#?}"
    );
    eprintln!("{}", warnings[0]);
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    let mut reset = 3.5f64.to_le_bytes().to_vec();
    reset.extend([1, 0, 5]);
    reset.extend(b"seven");
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        reset,
        "`count` is its declared start, \"seven\": the 8 is gone"
    );

    // The new code runs on what was kept.
    w.use_on(post);
    let mut after = 4.5f64.to_le_bytes().to_vec();
    after.extend([1, 0, 5]);
    after.extend(b"eight");
    assert_eq!(support::part(&mut w.server, post, PUBLIC), after);
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// R9d: predicted code that stops reaching a component with settings changes how
/// that component's settings part is replicated (to the owner's machine or not).
/// The build warns that the edit needs a restart, and the engine refuses it.
///
/// The rule is about the mod's own parts, so the staff here needs a cooldown and
/// effects of its own mod: the compiler's fixtures in place of base's, which the test
/// mod takes across mods (ladder-on-base). The two effects it applies are still
/// base-player's, loaded with what it needs.
#[test]
fn dropping_the_cooldown_is_refused_for_replication() {
    const MOD_ID: &str = "patina-frost";
    let own = |dir: &Path| {
        for f in ["cooldown", "effects"] {
            std::fs::copy(
                repo().join(format!("crates/patina-db/tests/fixtures/{f}.pta")),
                dir.join(format!("scripts/{f}.pta")),
            )
            .unwrap();
        }
        let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
        let toml: String = toml
            .lines()
            .filter(|l| !l.starts_with("base-logic =") && !l.starts_with("base-vitals ="))
            .map(|l| format!("{l}\n"))
            .collect();
        std::fs::write(dir.join("mod.toml"), toml).unwrap();
    };
    let mut w = live_prepared(
        MOD_ID,
        &support::standins_and_base(&["base-player"]),
        &[
            "patina-frost:frost_staff",
            "patina-frost:frost_staff--public",
            "patina-frost:frost_staff--settings",
            "patina-frost:cooldown",
            "patina-frost:cooldown--settings",
            "patina-frost:effects",
            "patina-frost:effects--public",
        ],
        ServeOptions::default(),
        own,
    );
    let warnings = w.save("frost_staff.pta", |s| {
        s.replace(
            "    needs cooldown: Cooldown              // per: player\n",
            "",
        )
        .replace("        if !cooldown.ready_for(holder) { return }\n", "")
        .replace("        cooldown.start_for(holder)\n", "")
    });
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    eprintln!("{}", warnings[0]);
    assert_eq!(
        warnings[0],
        "scripts/cooldown.pta:6:11 P0970 this edit needs a restart: `Cooldown`'s settings stop \
         being sent to players' machines (no predicted code reads them any more), and the \
         engine changes who a part is sent to only at a start"
    );
    reload::refused_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    let words = reload::refusal_words(&w.ada);
    assert!(words.contains("cooldown--settings"), "{words}");
    eprintln!("the engine: {words}");
    assert!(words.contains("replication changed"), "{words}");
    // The staff restored, the engine takes the save: what it refused was the edit.
    let warnings = w.save("frost_staff.pta", |s| {
        s.replace(
            "component FrostStaff {\n",
            "component FrostStaff {\n    needs cooldown: Cooldown              // per: player\n",
        )
        .replace(
            "        if frozen { return }\n",
            "        if !cooldown.ready_for(holder) { return }\n        if frozen { return }\n",
        )
        .replace(
            "        casts += 1\n",
            "        cooldown.start_for(holder)\n        casts += 1\n",
        )
    });
    // The build compares a save with what the game runs, which the refused reload
    // left as it was: the way back is no edit to it (D55).
    assert!(warnings.is_empty(), "restored: {warnings:#?}");
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// R4 and R9c: a script deleted under a live game, then put back. Deleted: the build
/// warns that its component goes (`P0972`), and the engine takes the component's
/// parts off the entities that carry them. Put back: the engine's development reload
/// adds it again (`reload_adds_components`), so the build says nothing: the door that
/// stands and every door spawned after carry it, at its starting values.
#[test]
fn a_script_deleted_and_restored_under_a_live_game() {
    const MOD_ID: &str = "patina-door";
    const HINGE: &str = "patina-door:hinge";
    const LOG: &str = "patina-door:door_log";
    const LOG_PUBLIC: &str = "patina-door:door_log--public";
    let mut w = live(
        MOD_ID,
        "test-patina",
        &[
            r#""manifold-item:container": (layout: "test:pockets")"#,
            r#""manifold-gameplay:loadout": (slots: [(section: "pockets", index: 0, item: "test:brass_key", count: 1)])"#,
        ],
        ServeOptions::default().with_model_catalog(),
    );
    let door = support::spawn(
        &mut w.server,
        "patina-door:door",
        w.at + glam::Vec3::new(1.5, 0.0, 0.0),
    );
    w.step(2);
    let open = |w: &mut Live| support::part(&mut w.server, door, HINGE) == [1];
    w.use_on(door);
    assert!(open(&mut w), "the key opens the door");
    w.step(2);
    assert_eq!(
        support::first_int(&mut w.server, door, LOG_PUBLIC),
        1,
        "and the DoorLog counted it"
    );

    // Deleted.
    let log = w.session.file("door_log.pta");
    std::fs::remove_file(w.session.dir.join("scripts/door_log.pta")).unwrap();
    let saved = w.session.build().expect("the mod builds without it");
    eprintln!("deleted: {:#?}", saved.warnings);
    assert!(
        saved.warnings.iter().any(|x| x.contains(" P0972 ")),
        "the build says the component goes: {:#?}",
        saved.warnings
    );
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    assert_eq!(
        (
            support::part_or_none(&mut w.server, door, LOG),
            support::part_or_none(&mut w.server, door, LOG_PUBLIC)
        ),
        (None, None),
        "the door no longer carries the DoorLog"
    );
    w.use_on(door);
    assert!(!open(&mut w), "and still works: the use closed it");

    // Put back.
    std::fs::write(w.session.dir.join("scripts/door_log.pta"), log).unwrap();
    let saved = w.session.build().expect("the mod builds with it");
    eprintln!("restored: {:#?}", saved.warnings);
    assert!(
        saved.warnings.is_empty(),
        "the engine adds a returning component live: {:#?}",
        saved.warnings
    );
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    // The standing door carries a DoorLog again, as its archetype lists it, from
    // its starting value; so does a door spawned after the reload.
    assert_eq!(
        support::first_int(&mut w.server, door, LOG_PUBLIC),
        0,
        "the standing door has its DoorLog back, at its starting value"
    );
    w.use_on(door);
    assert!(open(&mut w), "and still works");
    w.step(2);
    assert_eq!(
        support::first_int(&mut w.server, door, LOG_PUBLIC),
        1,
        "and the DoorLog counts again"
    );
    let second = support::spawn(
        &mut w.server,
        "patina-door:door",
        w.at + glam::Vec3::new(-1.5, 0.0, 0.0),
    );
    w.step(2);
    assert_eq!(
        support::first_int(&mut w.server, second, LOG_PUBLIC),
        0,
        "a door spawned after the reload carries one too"
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// D09 with the engine's E1. `shifty`'s release is in the probes' ledger; a save that
/// moves its shape declares a draft of version 2, the same draft at every such save,
/// and the engine carries a draft's copies over by name. So two shape-changing saves
/// keep a live value (the second was refused when each save was a version of its own:
/// a changed shape at an unchanged version); a world saved under the draft opens under
/// another of its shapes; and taking the edits back to the release's shape keeps the
/// development world's values.
#[test]
fn d09_a_draft_carries_values_by_name_through_saves_a_restart_and_a_revert() {
    const MOD_ID: &str = "patina-probes";
    const PUBLIC: &str = "patina-probes:shifty--public";
    let saves = tempfile::tempdir().unwrap();
    let options = || ServeOptions::default().saves_in(saves.path().to_path_buf());
    let mut w = live(MOD_ID, "base-standins", &[], options());
    let release = w.session.file("shifty.pta");
    let post = support::spawn(
        &mut w.server,
        "patina-probes:shifty_post",
        w.at + glam::Vec3::new(1.5, 0.0, 0.0),
    );
    w.step(2);
    w.use_on(post);
    let id = support::durable(&mut w.server, post);
    // span 3.5 s, mode calm (the first case), count 8.
    let mut used = 3.5f64.to_le_bytes().to_vec();
    used.extend([0, 16]);
    assert_eq!(support::part(&mut w.server, post, PUBLIC), used);

    // Two saves that each add a var: one draft, and the values carried by name.
    let _ = w.save("shifty.pta", |s| {
        s.replace(
            "    sync var count = 7\n",
            "    sync var count = 7\n    sync var extra = 3\n",
        )
    });
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    let mut one = used.clone();
    one.push(6);
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        one,
        "extra starts at 3"
    );
    let _ = w.save("shifty.pta", |s| {
        s.replace(
            "    sync var extra = 3\n",
            "    sync var extra = 3\n    sync var more = 2\n",
        )
    });
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    let mut two = one.clone();
    two.push(4);
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        two,
        "the second save of the draft kept every value"
    );

    // The world is saved under that shape, and opened under another of the draft's.
    let mut w = w.restart(options(), |session| {
        let text = session
            .file("shifty.pta")
            .replace("    sync var more = 2\n", "");
        session
            .save("shifty.pta", &text)
            .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    });
    // The saved post comes back with its chunk.
    let mut found = None;
    for _ in 0..400 {
        found = w
            .server
            .with_world(move |world| manifold_engine::entity_identity::resolve(world, id))
            .unwrap();
        if found.is_some() {
            break;
        }
        w.step(1);
    }
    let post = found
        .expect("the saved post is in the world again")
        .to_bits();
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        one,
        "the saved world kept span, mode, count and extra"
    );

    // Back to the release's shape: the values stay.
    let _ = w.save("shifty.pta", |_| release.clone());
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], MOD_ID);
    assert_eq!(support::part(&mut w.server, post, PUBLIC), used);
    w.use_on(post);
    let mut after = 4.5f64.to_le_bytes().to_vec();
    after.extend([0, 18]);
    assert_eq!(support::part(&mut w.server, post, PUBLIC), after);
    w.no_problems();
    w.server.shutdown().unwrap();
}
