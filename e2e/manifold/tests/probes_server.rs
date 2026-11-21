//! Server rules, one finding of the foundation review a test: the components of
//! `tests/mods/patina-probes` on posts in a headless server with one player, used as
//! the interaction system decides a use.
//!
//! Each test reads engine state from outside: a part's bytes on the server, what the
//! player's client was sent, the task table, the script problems, what the player
//! was told.
//!
//! - `an_optional_enum_var_starts_as_none` (BK3)
//! - `a_component_named_once_in_an_archetype_is_all_of_it` (BK7, D1; the engine's 3b)
//! - `a_call_chain_that_comes_back_loses_nothing` (BK9 = IR-F3)
//! - `a_refused_pause_ends_its_task` (BK8, the engine's E3)
//! - `a_call_that_waits_nested_too_deep_fails_at_the_call`
//! - `each_int_operator_overflows_as_a_fault`
//! - `a_handler_that_waits_finishes_later`
//! - `a_match_takes_a_cases_values_apart` (rung 8)
//! - `what_rung_9_added_runs`: each list function, a range (empty, of one number,
//!   with a wait in each turn), `?.` through a component, an event with values,
//!   `max` and `min` (`lister.pta`)
//! - `what_rung_10_added_runs`: a map's operations, `count(test)`, a moment, a player
//!   kept in a map and compared, failing with values, `?? continue` (`ledger.pta`)
//! - `what_rung_11_added_runs`: a place's arithmetic, `random(in:)`, `random_offset`,
//!   `world.clock.is_night`, `world.block_at`, `world.is_empty`, in a block's use
//!   (`plot.pta`)
//! - `what_rung_12_added_runs`: a creature (`jay.pta`, its brain in `data/brains`): a
//!   condition hook, a target hook from a var, `remember` and `recall` of each kind a
//!   script reads (a flag, an int, a number, a place, an entity), `forget`, and
//!   `remember`'s `for:` in the world's ticks, each read back by the engine too
//! - `what_the_strings_do`: each of a string's operations (C02, `strings.pta`), and a
//!   string they made kept in a part
//! - `the_cost_of_each_string_operation`: their fuel on fixed inputs, gated (a
//!   release gate)
//! - `d02_two_runs_of_one_tick_keep_both_vars_of_a_new_part` (D02; the engine's D04)

mod support;

use manifold_engine::dyn_value::DynScalar;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack, repo};

const MOD_ID: &str = "patina-probes";

struct World {
    server: Server,
    ada: Client,
    /// Ada's body.
    user: u64,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The probes built by the driver and a development session with one player. `pack`
/// are files (each a path and its text) added to the players' data pack, which the
/// compiler never reads.
fn world(pack: &[(&str, &str)]) -> World {
    world_with(&[], pack)
}

/// [`world`], with `files` (each a path in the mod and its text) added to the mod's
/// sources before it is built.
fn world_with(files: &[(&str, &str)], pack: &[(&str, &str)]) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    for (rel, text) in files {
        support::write(&dir, rel, text);
    }
    Session::open(&dir, &[repo().join("tests/mods/base-standins")])
        .build()
        .unwrap_or_else(|e| panic!("the probes compile: {e:#?}"));
    serve(&dir, tmp, pack)
}

fn serve(dir: &std::path::Path, tmp: tempfile::TempDir, pack: &[(&str, &str)]) -> World {
    let players = tmp.path().join("patina-e2e-probe");
    player_pack(&players, "patina-e2e-probe", &[], false);
    for (rel, text) in pack {
        support::write(&players, rel, text);
    }
    let booted = ModTest::at(dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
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
    World {
        server,
        ada,
        user,
        at,
        _tmp: tmp,
    }
}

impl World {
    /// Spawn `archetype` beside the player.
    fn post(&mut self, archetype: &str) -> u64 {
        let post = support::spawn(
            &mut self.server,
            archetype,
            self.at + glam::Vec3::new(1.5, 0.0, 0.0),
        );
        self.step(2);
        post
    }

    fn step(&mut self, ticks: u32) {
        self.server.step_with(&mut [&mut self.ada], ticks).unwrap();
    }

    /// `user` uses `target`, and the handler runs.
    fn use_by(&mut self, user: u64, target: u64) {
        support::use_entity(&mut self.server, user, target);
        self.step(2);
    }

    /// The player uses `post`.
    fn use_post(&mut self, post: u64) {
        self.use_by(self.user, post);
    }

    /// The ints of part `key` on `entity` on the server.
    fn held(&mut self, entity: u64, key: &str) -> Vec<i64> {
        ints(&support::part(&mut self.server, entity, key))
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

fn script(name: &str) -> String {
    std::fs::read_to_string(repo().join("tests/mods/patina-probes/scripts").join(name)).unwrap()
}

/// BK3: a var that may be `none` of an enum starts as none and is, to the engine, an
/// option of that enum. Before the fix it was declared a number and started as the
/// enum's first case, so the handler below would have counted 1, not 100.
#[test]
fn an_optional_enum_var_starts_as_none() {
    const PUBLIC: &str = "patina-probes:flag--public";
    let mut w = world(&[]);
    let post = w.post("patina-probes:flag_post");

    // What an inspector reads of the part: the engine's own decoding by the
    // declared schema. `holder` is an option, and holds nothing.
    let read = |w: &mut World| -> Vec<(String, DynScalar)> {
        let bytes = support::part(&mut w.server, post, PUBLIC);
        w.server
            .with_world(move |world| {
                let registry = world.resource::<manifold_server_state::NovelComponentRegistry>();
                let schema = registry
                    .by_key(PUBLIC)
                    .expect("the part is declared")
                    .schema
                    .clone();
                manifold_engine::dyn_value::decode(&schema, &bytes)
                    .expect("the bytes are what the schema says")
                    .fields
                    .into_iter()
                    .map(|(name, value)| (name.to_string(), value))
                    .collect()
            })
            .unwrap()
    };
    let fresh = read(&mut w);
    assert_eq!(fresh[0].0, "holder");
    assert_eq!(
        fresh[0].1,
        DynScalar::Option(None),
        "a fresh `holder` is none, as an option"
    );
    assert_eq!(fresh[1], ("seen".to_string(), DynScalar::I64(0)));
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        [0, 0],
        "the none tag, then `seen`"
    );

    // The handler reads none: `seen` goes up by 100, and it takes the flag.
    w.use_post(post);
    let taken = read(&mut w);
    assert_eq!(taken[1].1, DynScalar::I64(100), "the handler read none");
    assert!(
        matches!(&taken[0].1, DynScalar::Option(Some(inner)) if matches!(**inner, DynScalar::Enum { .. })),
        "`holder` is now a case of the enum: {:?}",
        taken[0].1
    );
    // Tag, the case (`blue` is the second of `red, blue`), then 100.
    assert_eq!(support::part(&mut w.server, post, PUBLIC), [1, 1, 200, 1]);
    // And reads a team: by 1.
    w.use_post(post);
    assert_eq!(
        read(&mut w)[1].1,
        DynScalar::I64(101),
        "the handler read a team"
    );

    // The console's `/entity set` on another field of the part decodes and encodes
    // the whole part by its schema: the held team comes through it.
    let player = w.ada.player_id().unwrap();
    w.server
        .with_world(move |world| {
            world
                .resource_mut::<manifold_server_state::ConnectionPermission>()
                .set_overrides(player, vec!["entity.edit".to_string()], Vec::new());
        })
        .unwrap();
    w.ada
        .send_console(&format!("/entity set e:{post} {PUBLIC}.seen 7"));
    w.step(4);
    assert_eq!(
        support::part(&mut w.server, post, PUBLIC),
        [1, 1, 14],
        "set from the console, the holder kept"
    );
    w.use_post(post);
    assert_eq!(read(&mut w)[1].1, DynScalar::I64(8));
    // The client was sent the same bytes.
    w.step(4);
    assert_eq!(
        support::sent(&mut w.server, &w.ada, PUBLIC)
            .iter()
            .map(|(_, bytes)| bytes.clone())
            .collect::<Vec<_>>(),
        [vec![1, 1, 16]]
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// A usable post that names `Tally` by its key and lists none of its other parts.
const BARE_TALLY: &str = r#"Archetype(id: "patina-e2e-probe:bare_tally", persistence: Saved,
    components: {
        "manifold-sim:position": (),
        "manifold-gameplay:usable": (action: "patina-probes:use",
            volumes: [(min: (-3.0, -2.0, -3.0), max: (3.0, 3.0, 3.0), reach: 6.0, from_inside: true)]),
        "patina-probes:tally": (),
    })
"#;

/// BK7 and decision D1, as the engine's stage 3b built it: a component is one
/// thing, so an archetype that names it by its key carries every part of it. The
/// build accepts such an archetype in the mod's own data (it was `P0605`), and the
/// engine spawns the entity with the public part at its starting value (it spawned
/// the base part alone, and the part was added when code first changed a var).
/// Until 3b this test was `a_component_listed_by_its_base_part_gains_its_other_parts`.
#[test]
fn a_component_named_once_in_an_archetype_is_all_of_it() {
    const BASE: &str = "patina-probes:tally";
    const PUBLIC: &str = "patina-probes:tally--public";
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);

    // In the mod's own data the build accepts it.
    let own = "data/archetypes/bare_tally.ron";
    support::write(
        &dir,
        own,
        &BARE_TALLY.replace("patina-e2e-probe:bare_tally", "patina-probes:own_tally"),
    );
    let mut session = Session::open(&dir, &[repo().join("tests/mods/base-standins")]);
    session
        .build()
        .unwrap_or_else(|e| panic!("an archetype that names a component once builds: {e:#?}"));
    assert!(session.component().exists());

    // The engine gives both archetypes the whole component: the mod's own, and one
    // of a data pack the compiler never reads.
    let mut w = serve(&dir, tmp, &[("data/archetypes/bare_tally.ron", BARE_TALLY)]);
    for archetype in ["patina-probes:own_tally", "patina-e2e-probe:bare_tally"] {
        let post = w.post(archetype);
        assert_eq!(w.held(post, BASE), [0], "{archetype}");
        assert_eq!(
            support::part_or_none(&mut w.server, post, PUBLIC),
            Some(vec![0]),
            "{archetype}: the post is spawned with the public part, at its starting value"
        );

        // The handler reads `shown` and changes it, in the part the post has.
        w.use_post(post);
        assert_eq!(w.held(post, BASE), [1], "{archetype}");
        assert_eq!(
            w.held(post, PUBLIC),
            [5],
            "{archetype}: the starting value plus 5"
        );
        w.use_post(post);
        assert_eq!(w.held(post, BASE), [2], "{archetype}");
        assert_eq!(
            w.held(post, PUBLIC),
            [10],
            "{archetype}: and 5 more on the next use"
        );
    }
    w.step(6);
    assert_eq!(
        support::sent_ints(&mut w.server, &w.ada, PUBLIC),
        [10, 10],
        "the client is sent each post's part"
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// BK9 = IR-F3: a call on another entity that comes back to a component the run
/// already holds. Before the fix the callee's callback ran on a second copy of the
/// caller's vars and one write-back overwrote the other: the caller ended at 10 or
/// at 1, and never read the 11.
#[test]
fn a_call_chain_that_comes_back_loses_nothing() {
    const PUBLIC: &str = "patina-probes:duel--public";
    let mut w = world(&[]);
    let a = w.post("patina-probes:duel_post");
    let b = w.post("patina-probes:duel_post");
    // score, hits
    assert_eq!(
        (w.held(a, PUBLIC), w.held(b, PUBLIC)),
        (vec![0, 0], vec![0, 0])
    );

    // B uses A: A's handler adds 10, strikes B, and B's `strike` rewards A.
    w.use_by(b, a);
    assert_eq!(
        w.held(a, PUBLIC),
        [111, 0],
        "A kept its own 10 and the callback's 1, and read the 11 (so 100 more)"
    );
    assert_eq!(w.held(b, PUBLIC), [0, 1], "B was struck once");
    w.step(6);
    assert_eq!(
        support::sent_ints(&mut w.server, &w.ada, PUBLIC),
        [0, 111],
        "the client is sent both posts' scores"
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// One refused run of a waiting call: exactly one more problem than `before`, of this
/// mod, whose reason holds `reason`, at the line of `script` holding `line`.
fn one_problem_at(w: &mut World, before: usize, reason: &str, script_name: &str, line: &str) {
    let problems = support::problems(&mut w.server);
    assert_eq!(problems.len(), before + 1, "one problem: {problems:#?}");
    let problem = problems.last().unwrap();
    eprintln!("{}", problem.notice());
    assert_eq!(problem.module, MOD_ID);
    assert!(
        problem.reason.contains(reason),
        "the reason: {}",
        problem.reason
    );
    let at = problem
        .primary_position()
        .unwrap_or_else(|| panic!("the problem names its line: {problem:#?}"));
    assert_eq!(
        (at.path.to_string(), at.line),
        (
            format!("scripts/{script_name}"),
            support::line_of(&script(script_name), line)
        )
    );
}

const HOARD: &str = "patina-probes:hoard--public";

/// A hoard post whose call is paused at its first wait, with `doublings` set: the
/// text it will keep across its second wait is 16 bytes doubled that many times.
fn a_hoard_at_its_first_wait(w: &mut World, doublings: i64) -> u64 {
    let post = w.post("patina-probes:hoard_post");
    support::set_setting(
        &mut w.server,
        post,
        "patina-probes:hoard--settings",
        0,
        DynScalar::I64(doublings),
    );
    w.step(2);
    w.use_post(post);
    w.step(2);
    // stage, kept, cleanups
    assert_eq!(w.held(post, HOARD), [2, 0, 0], "at the first wait");
    assert_eq!(support::tasks(&mut w.server, MOD_ID).len(), 1);
    post
}

/// BK8 and the engine's E3: a `pause` the engine refuses fails the stretch it ends
/// and ends the task. The engine keeps at most 16 KiB of a paused call's values;
/// `fill` asks it to keep 32.
#[test]
fn a_refused_pause_ends_its_task() {
    let mut w = world(&[]);
    let second = support::tick_rate(&mut w.server);

    // The control, 128 bytes: both waits are taken, the text is there after the
    // second, and the `defer` runs as the call ends.
    let small = a_hoard_at_its_first_wait(&mut w, 3);
    w.step(second + 5);
    assert_eq!(w.held(small, HOARD), [3, 0, 0], "at the second wait");
    w.step(2 * second + 5);
    assert_eq!(w.held(small, HOARD), [4, 1, 1], "done");
    assert!(support::tasks(&mut w.server, MOD_ID).is_empty());
    w.no_problems();

    // Eleven doublings: the second wait is refused.
    let big = a_hoard_at_its_first_wait(&mut w, 11);
    w.step(second + 5);
    let problems = support::problems(&mut w.server);
    for problem in &problems {
        eprintln!("{}", problem.notice());
        assert_eq!(problem.module, MOD_ID);
    }
    assert_eq!(
        problems.len(),
        1,
        "the refusal is one problem: {problems:#?}"
    );
    assert!(
        problems[0].reason.contains("pause was refused")
            && problems[0]
                .reason
                .contains("bytes of locals; at most 16384"),
        "the engine's reason, with its limit: {}",
        problems[0].reason
    );
    assert_eq!(
        w.held(big, HOARD)[0],
        2,
        "the stretch that ended in the refused wait is undone: `stage = 3` never happened"
    );
    assert!(
        support::tasks(&mut w.server, MOD_ID).is_empty(),
        "the task is ended, not left to be offered again"
    );
    // And it stays ended: nothing more happens, and nothing more is reported.
    let reported = problems.len();
    w.step(second * 4);
    assert_eq!(w.held(big, HOARD)[0], 2);
    assert_eq!(support::problems(&mut w.server).len(), reported);
    assert_eq!(w.held(small, HOARD), [4, 1, 1]);
    w.server.shutdown().unwrap();
}

/// What a refused pause is decided to be (the engine's E3, BK8): the task's one
/// failed resume. It is cancelled and resumed once more, at the wait it was last
/// paused at, to clean up, so its `defer` runs; and the failure is one problem, at
/// the wait that was refused. The engine counts and reports it (its half of PT-2);
/// the compiled code undoes the stretch and returns, so nothing is said twice.
#[test]
fn a_refused_pause_is_one_failed_resume_and_the_task_cleans_up() {
    let mut w = world(&[]);
    let second = support::tick_rate(&mut w.server);
    let big = a_hoard_at_its_first_wait(&mut w, 11);
    w.step(second + 5);
    w.step(second * 4);
    assert!(support::tasks(&mut w.server, MOD_ID).is_empty());
    assert_eq!(
        w.held(big, HOARD),
        [2, 0, 1],
        "undone to the first wait, then cancelled there: the `defer` ran once"
    );
    // One problem, the engine's own: the pause was refused, at the refused wait.
    // The engine names a paused call's place by the wait the code declared, which
    // is a line and no file, so the place is in the problem's entry.
    let problems = support::problems(&mut w.server);
    assert_eq!(problems.len(), 1, "one problem: {problems:#?}");
    let problem = &problems[0];
    eprintln!("{}", problem.notice());
    assert_eq!(problem.module, MOD_ID);
    assert!(
        problem.reason.contains("pause was refused"),
        "the reason: {}",
        problem.reason
    );
    let (function, line) = match &problem.entry {
        manifold_wasm_host_core::diagnostics::EntryLabel::TaskResume { function, line } => {
            (function.to_string(), *line)
        }
        other => panic!("the problem is a resumed task's: {other:?}"),
    };
    // Named by its function, not by the start site the declarations listed last
    // (D54).
    assert_eq!(function, "Hoard.fill");
    assert_eq!(
        line,
        support::line_of(&script("hoard.pta"), "wait 2s"),
        "at the wait that was refused"
    );
    w.server.shutdown().unwrap();
}

/// Calls that wait, nested: the engine keeps at most 32 frames of a paused call, and
/// the generated code refuses the call that would make a 33rd, at that call. `dive`
/// calls itself `depth` deep and waits at the bottom.
#[test]
fn a_call_that_waits_nested_too_deep_fails_at_the_call() {
    const PUBLIC: &str = "patina-probes:deep--public";
    const SETTINGS: &str = "patina-probes:deep--settings";
    let mut w = world(&[]);
    let second = support::tick_rate(&mut w.server);

    // 31 deep is 32 frames: the wait is taken and the call finishes.
    let most = w.post("patina-probes:deep_post");
    support::set_setting(&mut w.server, most, SETTINGS, 0, DynScalar::I64(31));
    w.step(2);
    w.use_post(most);
    w.step(2);
    assert_eq!(w.held(most, PUBLIC), [2], "at the bottom, waiting");
    let tasks = support::tasks(&mut w.server, MOD_ID);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].1.stack.len(), 32, "32 frames paused");
    w.step(second + 5);
    assert_eq!(w.held(most, PUBLIC), [3], "after the wait");
    assert!(support::tasks(&mut w.server, MOD_ID).is_empty());
    w.no_problems();

    // 32 deep would be 33.
    let deep = w.post("patina-probes:deep_post");
    support::set_setting(&mut w.server, deep, SETTINGS, 0, DynScalar::I64(32));
    w.step(2);
    w.use_post(deep);
    w.step(4);
    one_problem_at(
        &mut w,
        0,
        "nested too deep (at most 32)",
        "deep.pta",
        "dive(n - 1)",
    );
    assert_eq!(w.held(deep, PUBLIC), [1], "the task's run is undone");
    assert!(support::tasks(&mut w.server, MOD_ID).is_empty());
    w.step(second * 3);
    assert_eq!(w.held(deep, PUBLIC), [1]);
    assert_eq!(support::problems(&mut w.server).len(), 1);
    w.server.shutdown().unwrap();
}

/// An int that overflows fails its run, for every operator: undone, with a problem
/// at its line. `+` ran as wasm already (`counter.rs`); the others ran only in an
/// interpreter written in a test.
#[test]
fn each_int_operator_overflows_as_a_fault() {
    const PUBLIC: &str = "patina-probes:overflow--public";
    const SETTINGS: &str = "patina-probes:overflow--settings";
    let mut w = world(&[]);
    let source = script("overflow.pta");
    let cases = [
        (1, "kept = small - 1", "`-` overflowed"),
        (2, "kept = big * 2", "`*` overflowed"),
        (3, "kept = -small", "`-` overflowed"),
        (4, "kept = small div -1", "`div` overflowed"),
    ];
    // A handler system that fails three runs in a row is switched off until its code
    // reloads, so a use that fits goes between the failing ones.
    let good = w.post("patina-probes:overflow_post");
    support::set_setting(&mut w.server, good, SETTINGS, 0, DynScalar::I64(5));
    w.step(2);
    for (op, line, reason) in cases {
        let post = w.post("patina-probes:overflow_post");
        support::set_setting(&mut w.server, post, SETTINGS, 0, DynScalar::I64(op));
        w.step(2);
        let before = support::problems(&mut w.server).len();
        w.use_post(post);
        let problems = support::problems(&mut w.server);
        assert_eq!(
            problems.len(),
            before + 1,
            "op {op}: one problem: {problems:#?}"
        );
        let problem = problems.last().unwrap();
        assert!(
            problem.reason.contains(reason),
            "op {op}: {}",
            problem.reason
        );
        assert_eq!(
            problem
                .primary_position()
                .map(|p| (p.path.to_string(), p.line)),
            Some((
                "scripts/overflow.pta".to_string(),
                support::line_of(&source, line)
            )),
            "op {op}: at its line"
        );
        assert_eq!(w.held(post, PUBLIC), [0], "op {op}: the run is undone");
        // The control: a sum that fits is kept, with no problem.
        w.use_post(good);
        assert_eq!(w.held(good, PUBLIC), [7]);
        assert_eq!(support::problems(&mut w.server).len(), before + 1);
    }
    assert_eq!(support::problems(&mut w.server).len(), cases.len());
    w.server.shutdown().unwrap();
}

/// A handler that waits is a task its event starts: linked before, never run.
#[test]
fn a_handler_that_waits_finishes_later() {
    const PUBLIC: &str = "patina-probes:bell--public";
    let mut w = world(&[]);
    let second = support::tick_rate(&mut w.server);
    let post = w.post("patina-probes:bell_post");
    let told = |w: &World| {
        w.ada
            .messages()
            .iter()
            .filter(|m| support::is_text(&m.text, "Rung twice"))
            .count()
    };

    w.use_post(post);
    w.step(2);
    assert_eq!(w.held(post, PUBLIC), [1], "rung once, and waiting");
    let tasks = support::tasks(&mut w.server, MOD_ID);
    assert_eq!(tasks.len(), 1, "{tasks:#?}");
    assert_eq!(
        tasks[0].0,
        support::durable(&mut w.server, post),
        "the post owns the paused handler"
    );
    assert_eq!(told(&w), 0, "nothing said yet");
    // Half way through the wait it is still waiting.
    w.step(second);
    assert_eq!(w.held(post, PUBLIC), [1]);
    assert_eq!(told(&w), 0);
    w.step(second + 8);
    assert_eq!(w.held(post, PUBLIC), [2], "two seconds later: rung again");
    assert_eq!(told(&w), 1, "and the player who used it is told, once");
    assert!(support::tasks(&mut w.server, MOD_ID).is_empty());
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// The suite's own readers run closures on the server's tick thread
/// (`Server::with_world`), and several of them panic when what they were asked
/// about is not there (`support::position` of an entity that is gone). Such a
/// panic used to take the tick thread down holding the world: the helper said
/// only that the thread had exited, and the test's next step waited until the
/// runner's limit (nine minutes, once). It now fails the helper's call with the
/// panic's own words, and every later call fails at once.
#[test]
fn a_reader_that_panics_in_the_world_fails_with_its_words_and_nothing_hangs() {
    let mut w = world(&[]);
    w.step(2);
    let started = std::time::Instant::now();
    // No entity has these bits.
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        support::position(&mut w.server, 0)
    }));
    let panic = out.expect_err("the reader fails");
    let words = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    eprintln!("the reader's failure: {words}");
    assert!(
        words.contains("unwrap"),
        "the closure's own panic is in the failure: {words}"
    );
    // The server stopped there: the next step fails at once, it does not wait.
    let next = w.server.step_with(&mut [&mut w.ada], 1);
    assert!(next.is_err(), "a step after the panic fails");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "and nothing waited: {:?}",
        started.elapsed()
    );
    let _ = w.server.shutdown();
}

/// Rung 8: `match` on an enum whose cases carry values. Each arm is taken for its
/// own case, and its names hold that case's values, in order or by label, with `_`
/// for one not wanted.
#[test]
fn a_match_takes_a_cases_values_apart() {
    const PUBLIC: &str = "patina-probes:orders--public";
    let mut w = world(&[]);
    let post = w.post("patina-probes:orders_post");
    // turn, total
    assert_eq!(w.held(post, PUBLIC), [0, 0]);
    w.use_post(post);
    assert_eq!(w.held(post, PUBLIC), [1, 1], "`.rest`");
    w.use_post(post);
    assert_eq!(
        w.held(post, PUBLIC),
        [2, 71],
        "`.go(steps, fast)`: 7 steps, fast"
    );
    w.use_post(post);
    assert_eq!(
        w.held(post, PUBLIC),
        [3, 3071],
        "`.say(_, times)`: three times"
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// Rung 9: each new thing run in the engine once (`lister.pta`). Four pebbles in a
/// row from the post; the Lister says what it found of them.
#[test]
fn what_rung_9_added_runs() {
    const LISTER: &str = "patina-probes:lister--public";
    const PEBBLE: &str = "patina-probes:pebble--public";
    const SCALE: &str = "patina-probes:scale--public";
    // A pebble of each weight, in the players' pack.
    let weights = [3i64, 9, 1, 4];
    let files: Vec<(String, String)> = weights
        .iter()
        .map(|weight| {
            (
                format!("data/archetypes/pebble_{weight}.ron"),
                format!(
                    r#"Archetype(id: "patina-e2e-probe:pebble_{weight}", persistence: Session,
    components: {{
        "manifold-sim:position": (),
        "patina-probes:pebble": (),
        "patina-probes:pebble--public": (weight: {weight}, weighings: 0),
        "patina-probes:scale": (),
        "patina-probes:scale--public": (),
    }})
"#
                ),
            )
        })
        .collect();
    let pack: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let mut w = world(&pack);
    let post = w.post("patina-probes:lister_post");
    // 1 m from the post weighs 3, then 9, 1 and 4, a metre apart.
    let mut pebbles = Vec::new();
    for (k, weight) in weights.iter().enumerate() {
        let at = w.at + glam::Vec3::new(2.5 + k as f32, 0.0, 0.0);
        pebbles.push(support::spawn(
            &mut w.server,
            &format!("patina-e2e-probe:pebble_{weight}"),
            at,
        ));
    }
    w.step(2);

    w.use_post(post);
    assert_eq!(
        w.held(post, LISTER),
        [
            4, // found
            3, // the nearest's weight (`first`)
            4, // the farthest's (`last`)
            9, // `max_by`
            1, // `min_by`
            1, // `any` weighs more than 5
            3, // `filter` kept three that weigh more than 2
            0, // `3..2` has no turn
            4, // `4..4` has one, of 4
            0, // the turns that wait have not come yet
            7, // max(4, 7)
            4, // min(4, 7)
            2, // a range that ends at the largest int runs its last turn and ends
        ]
    );
    // `kept?.Pebble?.weigh(entity)` reached the nearest pebble, whose event told
    // the Scale beside it who weighed it and what it weighs.
    w.step(2);
    assert_eq!(w.held(pebbles[0], PEBBLE), [3, 1], "weighed once");
    assert_eq!(w.held(pebbles[0], SCALE), [3], "and heard, with its weight");
    assert_eq!(w.held(pebbles[1], PEBBLE), [9, 0], "no other was");
    // The range with a wait in each turn: 1 + 2 + 3, a tenth of a second apart.
    let second = support::tick_rate(&mut w.server);
    w.step(second);
    assert_eq!(w.held(post, LISTER)[9], 6);
    assert!(support::tasks(&mut w.server, MOD_ID).is_empty());
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// Rung 10: each new thing run in the engine once (`ledger.pta`): a map of ints set,
/// set again, an entry taken out, read back, walked and counted; a moment; a player
/// kept in a map and compared; a failure that carries a value, matched; `?? continue`.
#[test]
fn what_rung_10_added_runs() {
    const PUBLIC: &str = "patina-probes:ledger--public";
    let mut w = world(&[]);
    let post = w.post("patina-probes:ledger_post");
    w.use_post(post);
    assert_eq!(
        w.held(post, PUBLIC),
        [
            31,  // `marks[3]`, set again in place
            2,   // entries left after one taken out
            4,   // the keys walked over, 3 and 1, in the order added
            1,   // `count(v => v > 15)`
            1,   // a second on is later
            1,   // the player kept in the map is the one who used it
            103, // `.too_few(3)`, matched
            30,  // `?? continue` skipped the turn that failed
        ]
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// Rung 11: what a block adds, each run once in the engine (`plot.pta`), in a
/// plot's use: each of its properties holds what one thing gave.
#[test]
fn what_rung_11_added_runs() {
    use manifold_world::{BlockPos, BlockRegistry, WorldSpaceId};
    const PLOT: &str = "patina-probes:plot";
    let mut w = world(&[]);
    let at = [
        w.at.x.floor() as i32 + 2,
        w.at.y.floor() as i32,
        w.at.z.floor() as i32,
    ];
    w.server.set_block(at, PLOT).unwrap();
    w.step(2);
    assert_eq!(w.server.block_at(at).unwrap().as_deref(), Some(PLOT));
    let user = w.user;
    let id = support::durable(&mut w.server, user);
    let peer = w.ada.player_id().unwrap();
    let heard = w
        .server
        .with_world(move |world| {
            let pos = BlockPos::new(at[0], at[1], at[2]);
            let value =
                manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, pos)
                    .expect("the plot");
            manifold_server_state::block_events::queue_use(
                world,
                WorldSpaceId::DEFAULT,
                pos,
                value,
                (user, id),
                peer,
            )
        })
        .unwrap();
    assert!(heard, "the plot's use is heard");
    w.step(4);
    let props: Vec<Option<String>> = w
        .server
        .with_world(move |world| {
            let registry = {
                let resources = world.resources_ref();
                std::sync::Arc::clone(&*resources.get::<std::sync::Arc<BlockRegistry>>())
            };
            let value = manifold_server_state::script_edit::block_at(
                world,
                WorldSpaceId::DEFAULT,
                BlockPos::new(at[0], at[1], at[2]),
            )
            .expect("the plot");
            ["rise", "drawn", "offset", "night", "own", "clear"]
                .iter()
                .map(|name| registry.prop_text(value, name))
                .collect()
        })
        .unwrap();
    let props: Vec<&str> = props.iter().map(|p| p.as_deref().unwrap_or("?")).collect();
    let drawn: i64 = props[1].parse().unwrap();
    assert!((2..=4).contains(&drawn), "`random(in: 2..4)`: {drawn}");
    assert_eq!(
        [props[0], props[2], props[3], props[4], props[5]],
        [
            "1",     // `here.above.y == here.y + 1`
            "true",  // `here + random_offset(within: 1)` is within 1
            "false", // no night in a world with no sky
            "true",  // `world.block_at(here)` is the plot
            "true",  // `world.is_empty(here.above)`
        ]
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// Rung 12: the jay (`jay.pta`), a creature whose brain runs `hop` while its
/// `restless` holds (a condition hook), flies to its `spot` (a target hook from a
/// var) and runs `probe`, a task that remembers and recalls each kind a script reads,
/// forgets one, and remembers one `for:` half a second. Each line once, in a world
/// with a floor (an agent walks).
#[test]
fn what_rung_12_added_runs() {
    use manifold_ai::api::AgentKey;
    use manifold_ai::api::trace::{TaskEvent, TraceRecord};
    use manifold_ai::memory::MemoryValue;
    use manifold_ecs::Entity;
    const JAY: &str = "patina-probes:jay";
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    Session::open(&dir, &[repo().join("tests/mods/base-standins")])
        .build()
        .unwrap_or_else(|e| panic!("the probes compile: {e:#?}"));
    let players = tmp.path().join("patina-e2e-probe");
    player_pack(&players, "patina-e2e-probe", &[], true);
    let mut server = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots")
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-probe:floor"),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 30).unwrap();
    let user = support::body_of(&mut server, ada.player_id().unwrap()).expect("ada's body");
    let at = support::position(&mut server, user);
    let jay = support::spawn(&mut server, JAY, at + glam::Vec3::new(2.0, 0.0, 0.0));
    let key = support::durable(&mut server, jay);
    server
        .with_world(move |world| {
            world
                .resource_mut::<manifold_ai::traces::DecisionTraces>()
                .watch(AgentKey(key));
        })
        .unwrap();
    // spot (an option of three f64s), wants (a byte), got, hops.
    let part = |server: &mut Server| {
        let b = support::part(server, jay, JAY);
        let mut at = if b[0] == 0 { 1 } else { 25 };
        let wants = b[at] != 0;
        at += 1;
        let got = support::int_at(&b, &mut at);
        let hops = support::int_at(&b, &mut at);
        (b[0] != 0, wants, got, hops)
    };
    let trace = |server: &mut Server| -> Vec<TraceRecord> {
        server
            .with_world(move |world| {
                world
                    .resource::<manifold_ai::traces::DecisionTraces>()
                    .rings
                    .get(&AgentKey(key))
                    .map(|r| r.frames.iter().flat_map(|f| f.records.clone()).collect())
                    .unwrap_or_default()
            })
            .unwrap()
    };
    server.step_with(&mut [&mut ada], 80).unwrap();
    assert_eq!(part(&mut server), (false, false, 0, 0), "nowhere to go");
    assert!(
        trace(&mut server).iter().any(|r| matches!(
            r,
            TraceRecord::Candidate {
                activity: 0,
                rejected: Some(_),
                ..
            }
        )),
        "`restless` said no, and the hop was not a candidate"
    );

    // A use gives it a spot: it hops there and probes, once.
    support::use_entity(&mut server, user, jay);
    let mut done = false;
    for _ in 0..400 {
        server.step_with(&mut [&mut ada], 1).unwrap();
        if part(&mut server).3 == 1 {
            done = true;
            break;
        }
    }
    assert!(done, "it hopped: {:#?}", support::notices(&mut server));
    assert_eq!(
        part(&mut server),
        (false, false, 111_111, 1),
        "each kind came back as written, and the forgotten one not at all"
    );
    let events: Vec<TaskEvent> = trace(&mut server)
        .into_iter()
        .filter_map(|r| match r {
            TraceRecord::Task { event, .. } => Some(event),
            _ => None,
        })
        .collect();
    assert!(
        events
            .iter()
            .filter(|e| **e == TaskEvent::Succeeded)
            .count()
            >= 2,
        "the move to its spot and the probe succeeded: {events:?}"
    );

    // The engine reads what the script remembered.
    let rate = u64::from(support::tick_rate(&mut server));
    let memories = server
        .with_world(move |world| {
            let e = Entity::from_bits(jay).unwrap();
            let read = |kind: &str| {
                manifold_server_state::ai::recall(world, e, kind).expect("a kind it remembers")
            };
            let pos = world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(e.0)
                .unwrap()
                .get()
                .0;
            let kinds = ["flag", "count", "weight", "place", "other", "gone"]
                .map(|k| read(&format!("patina-probes:jay_{k}")).map(|m| m.value));
            let brief = read("patina-probes:jay_brief").expect("remembered");
            (
                kinds,
                pos,
                brief.expires_tick - brief.written_tick,
                brief.value,
            )
        })
        .unwrap();
    let (kinds, pos, brief_for, brief) = memories;
    assert_eq!(kinds[0], Some(MemoryValue::Flag(true)));
    assert_eq!(kinds[1], Some(MemoryValue::Int(7)));
    assert_eq!(kinds[2], Some(MemoryValue::Number(2.5)));
    match &kinds[3] {
        Some(MemoryValue::Position(p)) => assert!(p.distance(pos) < 0.05, "{p} at {pos}"),
        other => panic!("a place: {other:?}"),
    }
    match &kinds[4] {
        Some(MemoryValue::Entity(e)) => assert_eq!(e.id, key, "itself"),
        other => panic!("an entity: {other:?}"),
    }
    assert_eq!(kinds[5], None, "forgotten");
    assert_eq!(brief, MemoryValue::Int(3));
    assert_eq!(
        brief_for,
        rate / 2,
        "`for: 0.5s` in the world's ticks, not its kind's ten seconds"
    );
    let calls = server
        .with_world(|world| {
            world
                .resource::<manifold_server_state::ai::AiHookReport>()
                .calls_by_hook
                .clone()
        })
        .unwrap();
    eprintln!("hook calls this tick: {calls:?}");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
}

/// C02: each of a string's operations run once in the engine (`strings.pta`), on
/// keys and a name with characters of two, three and four bytes: each var holds
/// what one gave, and a string they made is kept in the private part.
#[test]
fn what_the_strings_do() {
    let mut w = world(&[]);
    let post = w.post("patina-probes:strings_post");
    w.use_post(post);
    assert_eq!(
        w.held(post, "patina-probes:strings--public"),
        [
            6,    // the name's characters
            1,    // `ends_with`, true and false
            1,    // `before`, there and none
            1,    // `contains`, there and not
            11,   // `trimmed`, ASCII and Unicode white space
            1111, // `first(3)`, `first(99)`, `first(-1)`, `last(2)`
            33,   // `split(by:)`'s counts: the key's 3, "a,,b"'s 3
            22,   // the characters of the key's pieces
            6,    // the name split into characters
            111,  // `lowercased`, `uppercased`, others kept
            1,    // rung 13's `after` and `starts_with`
        ]
    );
    // `key.last(5).uppercased`, as the part keeps a string: its length, its bytes.
    assert_eq!(
        support::part(&mut w.server, post, "patina-probes:strings"),
        b"\x05SEEDS"
    );
    w.no_problems();
    w.server.shutdown().unwrap();
}

/// The fixed inputs of the cost test: a key, the key with spaces round it, a name
/// with characters of two, three and four bytes, and mixed case.
const KEY: &str = "game:harvest/first_seeds/seeds";
const SPACED: &str = "  game:harvest/first  ";
const NAME: &str = "Zoë/€𝄞";
const MIXED: &str = "Quest_A1/First_Seeds";

/// How many times each cost component's loop runs its operation.
const TURNS: i64 = 100;

/// Each operation the cost test measures: its component, and one turn of its loop
/// (`key`, `spaced`, `name`, `mixed` are the inputs; `n` an int and `t` a string
/// to keep a result in). `Base` is the loop alone.
const STRING_COSTS: &[(&str, &str)] = &[
    ("Base", "n += 1"),
    ("Length", "n += key.length"),
    ("LengthName", "n += name.length"),
    ("EndsWith", "if key.ends_with(\"/seeds\") { n += 1 }"),
    ("Before", "if let r = key.before(\"/seeds\") { n += 1 }"),
    ("Contains", "if key.contains(\"/seeds\") { n += 1 }"),
    ("Trimmed", "t = spaced.trimmed\n            n += 1"),
    ("First", "t = key.first(12)\n            n += 1"),
    ("Last", "t = key.last(5)\n            n += 1"),
    ("Split", "n += key.split(by: \"/\").count"),
    ("SplitChars", "n += name.split(by: \"\").count"),
    ("Lowercased", "t = mixed.lowercased\n            n += 1"),
    ("Uppercased", "t = mixed.uppercased\n            n += 1"),
    ("StartsWith", "if key.starts_with(\"game:\") { n += 1 }"),
    ("After", "if let r = key.after(\"game:\") { n += 1 }"),
];

/// Fuel per operation on the fixed inputs, as measured at release on the laptop
/// (the loop with it, less the loop alone, over [`TURNS`]; 2026-11-19, engine
/// `d3bc73a70b`): held to these with a tenth of slack. Fuel is a function of the
/// module's bytes, not of the profile or the machine: an earlier test-fast run on
/// the desktop gave the same numbers for the functions it shared with this code.
/// Re-pinned by batch B (2026-11-19, with perf-opt-1's optimiser, engines
/// `ef041bfd4f` and `6d2df9a353` alike), each the lower of its pin and the measure:
/// the four in-place prefix and suffix tests fell (folded and inlined: `ends_with`
/// 226 -> 212, `before` 240 -> 212, `starts_with` 187 -> 179, `after` 209 -> 179).
/// `length` (both), `split` and `split(by: "")` measure 8 more, a difference of two
/// runs that both fell (each run 26 less, the loop alone 826 less): left as pinned,
/// within their tenth.
const STRING_FUEL: &[(&str, f64)] = &[
    ("Length", 180.0),
    ("LengthName", 108.0),
    ("EndsWith", 212.0),
    ("Before", 212.0),
    ("Contains", 518.0),
    ("Trimmed", 279.0),
    ("First", 217.0),
    ("Last", 172.0),
    ("Split", 1248.0),
    ("SplitChars", 711.0),
    ("Lowercased", 236.0),
    ("Uppercased", 236.0),
    ("StartsWith", 179.0),
    ("After", 179.0),
];

/// C02: the fuel of each of a string's operations on fixed inputs, from the server's
/// cost ledger. Each operation runs in a loop of its own component's use; the loop
/// with it, less the loop alone, over the turns, is one operation.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_cost_of_each_string_operation() {
    let mut script = String::new();
    let mut posts = Vec::new();
    for (name, turn) in STRING_COSTS {
        script.push_str(&format!(
            "component Cost{name} {{
    var n = 0
    on use(other) {{
        let key: string = \"{KEY}\"
        let spaced: string = \"{SPACED}\"
        let name: string = \"{NAME}\"
        let mixed: string = \"{MIXED}\"
        var t = \"\"
        for i in 1..{TURNS} {{
            {turn}
        }}
        if t == \"x\" {{ n += 1 }}
    }}
}}
"
        ));
        let snake: String = name
            .chars()
            .flat_map(|c| {
                if c.is_uppercase() {
                    vec!['_', c.to_ascii_lowercase()]
                } else {
                    vec![c]
                }
            })
            .collect();
        let part = format!("patina-probes:cost{snake}");
        posts.push((
            *name,
            format!("data/archetypes/cost{snake}_post.ron"),
            format!(
                "Archetype(id: \"{part}_post\", persistence: Saved,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-gameplay:usable\": (action: \"patina-probes:use\",
            volumes: [(min: (-3.0, -2.0, -3.0), max: (3.0, 3.0, 3.0), reach: 6.0, from_inside: true)]),
        \"{part}\": (),
    }})
"
            ),
            format!("{part}_post"),
        ));
    }
    let mut files: Vec<(&str, &str)> = vec![("scripts/string_costs.pta", script.as_str())];
    for (_, path, text, _) in &posts {
        files.push((path.as_str(), text.as_str()));
    }
    let mut w = world_with(&files, &[]);
    let window = w
        .server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .window()
        })
        .unwrap();
    let mut fuel = Vec::new();
    for (name, _, _, archetype) in &posts {
        let post = w.post(archetype);
        // The cost window to itself.
        w.step(window + 1);
        w.use_post(post);
        // The use handler's label: `CostLength.use`.
        let label = format!("Cost{name}.");
        let row = w
            .server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                    .labels(Some(MOD_ID))
                    .into_iter()
                    .map(|r| (r.name.to_string(), r.stats.calls, r.stats.fuel))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        let (calls, f) = row
            .iter()
            .find(|(n, ..)| n.starts_with(&label) && n.contains("use"))
            .map(|(_, c, f)| (*c, *f))
            .unwrap_or_else(|| panic!("no `{label}` in the ledger: {row:#?}"));
        assert_eq!(calls, 1, "`{label}` ran once");
        fuel.push((*name, f));
    }
    w.no_problems();
    let base = fuel[0].1 as f64;
    let mut over = Vec::new();
    for (name, f) in &fuel[1..] {
        let per = (*f as f64 - base) / TURNS as f64;
        let pinned = STRING_FUEL.iter().find(|(n, _)| n == name).map(|(_, p)| *p);
        eprintln!(
            "string cost: {name}: {per:.1} fuel an operation (the run {f}, the loop alone {base}; pinned {pinned:?})"
        );
        if let Some(p) = pinned
            && per > p * 1.1
        {
            over.push(format!(
                "{name}: {per:.1} fuel is over the {p} pinned by more than a tenth"
            ));
        }
    }
    assert!(
        STRING_FUEL.len() == STRING_COSTS.len() - 1,
        "every operation is pinned"
    );
    assert!(over.is_empty(), "{over:#?}");
    w.server.shutdown().unwrap();
}

/// D02, the lost update (`racer.pta`): two runs of one tick each change their own var
/// of a part the post doesn't hold yet, and each adds it first. A post's first use
/// starts `later`, which waits a second and counts in `late`; its second use counts in
/// `now`. A use on the tick `later` wakes is a run of the entity system beside the task
/// system's resume, and both insert `Pair`. Until the engine laid a run's insert over
/// the tick's staged changes (its D04), the later of the two read no `Pair`, and its
/// insert replaced the earlier one's: one of `late` and `now` was lost.
///
/// When a use injected before a step is heard is the engine's: so four posts wake on
/// one tick, and their second uses come a tick apart around it. Each must end with
/// both counted.
#[test]
fn d02_two_runs_of_one_tick_keep_both_vars_of_a_new_part() {
    const PAIR: &str = "patina-probes:pair";
    let mut w = world(&[]);
    let posts: Vec<u64> = (0..4)
        .map(|i| {
            support::spawn(
                &mut w.server,
                "patina-probes:racer_post",
                w.at + glam::Vec3::new(1.5, 0.0, i as f32 * 0.5),
            )
        })
        .collect();
    w.step(2);
    for &post in &posts {
        support::use_entity(&mut w.server, w.user, post);
    }
    w.step(2);
    for &post in &posts {
        assert_eq!(
            support::part_or_none(&mut w.server, post, PAIR),
            None,
            "no `Pair` until something counts"
        );
    }
    let due: Vec<u64> = support::tasks(&mut w.server, MOD_ID)
        .iter()
        .filter_map(|(_, r)| r.wake.at_tick)
        .collect();
    assert_eq!(due.len(), 4, "each post's `later` waits: {due:?}");
    let due = due[0];
    assert!(w.server.tick() + 3 < due, "time to place the uses");
    for (k, &post) in posts.iter().enumerate() {
        // Post k's second use goes in before the step that ends on `due - 2 + k`.
        while w.server.tick() + 1 < due - 2 + k as u64 {
            w.step(1);
        }
        support::use_entity(&mut w.server, w.user, post);
        w.step(1);
    }
    w.step(4);
    for (k, &post) in posts.iter().enumerate() {
        assert_eq!(
            w.held(post, PAIR),
            [1, 1],
            "post {k}: `late` and `now` both counted"
        );
    }
    w.no_problems();
    w.server.shutdown().unwrap();
}
