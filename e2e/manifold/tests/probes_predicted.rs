//! Predicted code on two machines, one finding of the foundation review a test: the
//! components of `tests/mods/patina-probes`, each on the body of a predicting client
//! (`manifold-mod-test`'s `Presser`, its server's answers held back six ticks) and of
//! a second, plain player where the test needs one.
//!
//! Each test reads engine state from outside: a part's bytes on the server, what the
//! presser's own machine shows in the same call as the press ("at once"), what
//! another player's client was sent, the task table, the script problems. The presser
//! compares its predictions with the server's journals throughout, so "nothing
//! diverged" (`support::quiet`) is never said of predictions nobody compared.
//!
//! - `a_plain_var_beside_a_predicted_handler` (P1)
//! - `a_server_block_emits_and_starts_on_the_pressers_body` (P2)
//! - `predicted_code_changes_a_needed_components_synced_var` (P4)
//! - `a_server_block_may_despawn_what_the_aim_hit` (P10)
//! - `a_cue_in_a_server_block_is_heard_by_another_player` (P9)
//! - `a_tuned_asset_setting_reads_as_its_default_in_predicted_code` (a known gap)
//! - `a_predicted_release_agrees_on_both_machines`
//! - `a_server_block_calls_through_a_trait` (a trait call in `server { }`, 2026-12-04)

mod support;

use manifold_mod_test::{Client, ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack, repo};

const MOD_ID: &str = "patina-probes";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

struct Rig {
    server: Server,
    presser: Presser,
    /// The presser's body.
    me: u64,
    _tmp: tempfile::TempDir,
}

/// The probes built by the driver, a floor, and a predicting player whose body (as
/// every player's here) carries `parts`.
fn rig(parts: &[&str]) -> Rig {
    rig_with(parts, &[])
}

/// [`rig`], with `files` (each a path and its text) added to the players' data pack.
fn rig_with(parts: &[&str], files: &[(&str, &str)]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    Session::open(&dir, &[repo().join("tests/mods/base-standins")])
        .build()
        .unwrap_or_else(|e| panic!("the probes compile: {e:#?}"));
    let players = tmp.path().join("patina-e2e-probe");
    player_pack(&players, "patina-e2e-probe", parts, true);
    for (rel, text) in files {
        support::write(&players, rel, text);
    }
    let booted = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-probe:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    // Look down at the floor: both machines trace the same ray to it.
    presser.look(0.0, -1.4);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    let me = support::body_of(&mut server, presser.player_id().unwrap()).expect("its body");
    presser.take_cues();
    Rig {
        server,
        presser,
        me,
        _tmp: tmp,
    }
}

/// A second, plain player, streamed the world around them (sounds reach a player
/// who is). Gives their client and body.
fn another_player(server: &mut Server, presser: &mut Presser) -> (Client, u64) {
    let mut other = server.join("Other").expect("another player joins");
    for _ in 0..2000 {
        if other.chunk_frames() > 0 {
            break;
        }
        server
            .step_with_pressers(&mut [&mut other], &mut [presser], 1)
            .unwrap();
    }
    assert!(
        other.chunk_frames() > 0,
        "the other player is streamed the world"
    );
    server
        .step_with_pressers(&mut [&mut other], &mut [presser], 20)
        .unwrap();
    let body = support::body_of(server, other.player_id().unwrap()).expect("their body");
    (other, body)
}

/// The ints of part `key` on the presser's body as its own machine shows them.
fn shown(presser: &Presser, key: &str) -> Vec<i64> {
    ints(
        &support::presser_part(presser, key)
            .unwrap_or_else(|| panic!("the presser's machine holds no `{key}`")),
    )
}

/// The ints of part `key` on `entity` on the server.
fn held(server: &mut Server, entity: u64, key: &str) -> Vec<i64> {
    ints(&support::part(server, entity, key))
}

fn no_problems(server: &mut Server) {
    let problems = support::notices(server);
    assert!(
        problems.is_empty(),
        "no problem on the server: {problems:#?}"
    );
}

/// P1: a component with a plain `var` beside a predicted handler. The player's
/// machine has no server-only part; before the fix the entry wrote one back there on
/// every press, so the presser's run failed and nothing was ever shown.
#[test]
fn a_plain_var_beside_a_predicted_handler() {
    const BASE: &str = "patina-probes:total";
    const PUBLIC: &str = "patina-probes:total--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&[BASE, PUBLIC]);
    support::watch(&mut server, &mut presser, &mut []);
    assert_eq!(shown(&presser, PUBLIC), [0]);
    assert_eq!(held(&mut server, me, BASE), [0], "the server's total");

    presser.press("patina-probes:total").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [1], "the count, at once");
    assert!(
        presser.local_problems().is_empty(),
        "the presser's own run did not fail: {:#?}",
        presser.local_problems()
    );
    assert_eq!(
        held(&mut server, me, PUBLIC),
        [0],
        "the server hasn't run it yet"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, PUBLIC), [1], "the server counted it");
    assert_eq!(
        held(&mut server, me, BASE),
        [1],
        "and its block counted in the part only the server has"
    );
    assert!(
        support::presser_part(&presser, BASE).is_none(),
        "the presser's machine was never given the server-only part"
    );

    presser.press("patina-probes:total").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [2]);
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, PUBLIC), [2]);
    assert_eq!(held(&mut server, me, BASE), [2]);
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// P2: `emit` and `start` inside `server { }` act on the presser's own body. Before
/// the fix the body's lasting id was 0 there, so the event went to no handler and
/// the task belonged to no entity.
#[test]
fn a_server_block_emits_and_starts_on_the_pressers_body() {
    const PUBLIC: &str = "patina-probes:herald--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["patina-probes:herald", PUBLIC]);
    let (mut other, them) = another_player(&mut server, &mut presser);
    support::watch(&mut server, &mut presser, &mut [&mut other]);
    assert!(support::tasks(&mut server, MOD_ID).is_empty());

    presser.press("patina-probes:herald").unwrap();
    // casts, heard, ticked
    assert_eq!(shown(&presser, PUBLIC), [1, 0, 0], "the count, at once");
    support::until_answered(&mut server, &mut presser, &mut [&mut other]);
    // A raised event is heard in the next tick's walk.
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 2)
        .unwrap();
    assert_eq!(
        held(&mut server, me, PUBLIC),
        [1, 1, 0],
        "the presser's own body heard `fired`"
    );
    assert_eq!(
        held(&mut server, them, PUBLIC),
        [0, 0, 0],
        "and no other body did"
    );
    let tasks = support::tasks(&mut server, MOD_ID);
    assert_eq!(tasks.len(), 1, "one paused call: {tasks:#?}");
    assert_eq!(
        tasks[0].0,
        support::durable(&mut server, me),
        "and the presser's body owns it"
    );

    // `tick()` waits a second, then counts on the body that started it.
    let second = support::tick_rate(&mut server);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], second + 5)
        .unwrap();
    assert_eq!(
        held(&mut server, me, PUBLIC),
        [1, 1, 1],
        "the task ran on it"
    );
    assert_eq!(held(&mut server, them, PUBLIC), [0, 0, 0]);
    assert!(support::tasks(&mut server, MOD_ID).is_empty(), "and ended");
    // The presser's machine is sent what the server's own handlers did.
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(shown(&presser, PUBLIC), [1, 1, 1]);
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// P4: predicted code changes a synced var of a component it needs on the same body,
/// through that component's function. Before the fix the handler's `writes` left the
/// needed part out, and the presser's run failed on every press.
#[test]
fn predicted_code_changes_a_needed_components_synced_var() {
    const SHOTS: &str = "patina-probes:shooter--public";
    const ROUNDS: &str = "patina-probes:ammo--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["patina-probes:ammo", ROUNDS, "patina-probes:shooter", SHOTS]);
    support::watch(&mut server, &mut presser, &mut []);
    assert_eq!(
        (shown(&presser, SHOTS), shown(&presser, ROUNDS)),
        (vec![0], vec![6])
    );

    presser.press("patina-probes:shoot").unwrap();
    assert_eq!(shown(&presser, SHOTS), [1], "the shot, at once");
    assert_eq!(
        shown(&presser, ROUNDS),
        [5],
        "and the needed component's rounds, at once"
    );
    assert!(
        presser.local_problems().is_empty(),
        "{:#?}",
        presser.local_problems()
    );
    assert_eq!(
        held(&mut server, me, ROUNDS),
        [6],
        "the server hasn't run it yet"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, SHOTS), [1]);
    assert_eq!(held(&mut server, me, ROUNDS), [5]);

    // Six rounds: the seventh press takes the early `return` on both machines.
    for press in 2..=7i64 {
        presser.press("patina-probes:shoot").unwrap();
        let (shots, rounds) = (press.min(6), (6 - press).max(0));
        assert_eq!(shown(&presser, SHOTS), [shots], "press {press}, at once");
        assert_eq!(shown(&presser, ROUNDS), [rounds], "press {press}, at once");
        support::until_answered(&mut server, &mut presser, &mut []);
        assert_eq!(held(&mut server, me, SHOTS), [shots], "press {press}");
        assert_eq!(held(&mut server, me, ROUNDS), [rounds], "press {press}");
    }
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// A thing that is nobody's body, with a body's box for a trace to meet: the engine
/// protects a player's body from `despawn`.
const DUMMY: &str = r#"Archetype(id: "patina-e2e-probe:dummy", persistence: Session,
    components: {
        "manifold-sim:position": (),
        "manifold-sim:body-ref": (body: "patina-e2e-probe:frame"),
    })
"#;

/// P10: an entity op inside `server { }`. Before the fix a predicted handler declared
/// none of the engine's domains, so the op was refused there. The block removes what
/// the aim's trace hit, so it also shows a block reaching an entity that is not the
/// presser's.
///
/// The harness's presser sees other players' bodies only, so its own trace passes
/// the dummy and meets the floor behind it. Both machines still decide alike outside
/// the block (a hit, a count); which entity was hit is the server's to know.
#[test]
fn a_server_block_may_despawn_what_the_aim_hit() {
    const PUBLIC: &str = "patina-probes:vanisher--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig_with(
        &["patina-probes:vanisher", PUBLIC],
        &[("data/archetypes/dummy.ron", DUMMY)],
    );
    support::watch(&mut server, &mut presser, &mut []);
    // Ahead and down: the ray meets the floor some 5 m off.
    presser.look(0.0, -0.3);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();

    // The control: nothing but the floor under the aim. The block runs and has
    // nothing to remove.
    presser.press("patina-probes:vanish").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [1], "the count, at once");
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, PUBLIC), [1]);
    no_problems(&mut server);

    // The dummy stands 3 m ahead, in the ray's way.
    let at = support::position(&mut server, me);
    let dummy = support::spawn(
        &mut server,
        "patina-e2e-probe:dummy",
        at + manifold_player::forward(0.0, 0.0) * 3.0,
    );
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    assert!(support::alive(&mut server, dummy), "there until the press");

    presser.press("patina-probes:vanish").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [2], "the count, at once");
    assert!(
        support::alive(&mut server, dummy),
        "the server hasn't run it yet"
    );
    support::until_answered(&mut server, &mut presser, &mut []);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 4)
        .unwrap();
    no_problems(&mut server);
    assert_eq!(held(&mut server, me, PUBLIC), [2]);
    assert!(
        !support::alive(&mut server, dummy),
        "the block's `despawn` removed what the aim hit"
    );
    assert!(support::alive(&mut server, me));
    support::quiet(&mut presser);
    server.shutdown().unwrap();
}

/// A refusal inside `server { }` fails the server's run "at the line with what was
/// refused and the engine's reason" (decisions, "Failure"; BK8). Here the block's
/// `despawn` is aimed at another player's body, which the engine protects.
#[test]
fn a_refusal_in_a_server_block_names_its_line_and_reason() {
    const PUBLIC: &str = "patina-probes:vanisher--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["patina-probes:vanisher", PUBLIC]);
    let (mut other, them) = another_player(&mut server, &mut presser);
    let at = support::position(&mut server, me);
    support::place(
        &mut server,
        them,
        at + manifold_player::forward(0.0, 0.0) * 5.0,
    );
    presser.look(0.0, 0.0);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 10)
        .unwrap();

    presser.press("patina-probes:vanish").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [1], "predicted");
    support::until_answered(&mut server, &mut presser, &mut [&mut other]);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    // The server's run failed, so it is undone, and the presser's prediction with it.
    assert!(
        support::alive(&mut server, them),
        "a player's body is protected"
    );
    assert_eq!(
        held(&mut server, me, PUBLIC),
        [0],
        "the failed run is undone"
    );
    assert_eq!(
        shown(&presser, PUBLIC),
        [0],
        "and the prediction taken back"
    );
    let problems = support::problems(&mut server);
    assert_eq!(problems.len(), 1, "one problem: {problems:#?}");
    let problem = &problems[0];
    eprintln!("{}", problem.notice());
    let script =
        std::fs::read_to_string(repo().join("tests/mods/patina-probes/scripts/vanisher.pta"))
            .unwrap();
    let at = problem
        .primary_position()
        .unwrap_or_else(|| panic!("the problem names its line: {problem:#?}"));
    assert_eq!(
        (at.path.as_str(), at.line),
        (
            "scripts/vanisher.pta",
            support::line_of(&script, "other.despawn()")
        )
    );
    assert!(
        problem.reason.contains("protected"),
        "the engine's reason: {}",
        problem.reason
    );
    server.shutdown().unwrap();
}

/// How many of `client`'s sound events are `key`.
fn heard(server: &mut Server, client: &Client, key: &str) -> usize {
    let id = server
        .sound_event_id(key)
        .unwrap()
        .unwrap_or_else(|| panic!("`{key}` is a sound event"));
    client
        .sound_events()
        .iter()
        .filter(|s| s.event == id)
        .count()
}

/// P9: a cue inside `server { }` is a sound the server sends to the players in range.
/// Before the fix it was asked of the server's (absent) local cue queue and played
/// for nobody. The cue outside the block is the presser's own and goes to no one
/// else.
#[test]
fn a_cue_in_a_server_block_is_heard_by_another_player() {
    const PUBLIC: &str = "patina-probes:crier--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["patina-probes:crier", PUBLIC]);
    let (mut other, _) = another_player(&mut server, &mut presser);
    support::watch(&mut server, &mut presser, &mut [&mut other]);
    presser.take_cues();
    assert_eq!(heard(&mut server, &other, "base:hook_thunk"), 0);

    presser.press("patina-probes:cry").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [1]);
    assert_eq!(
        presser.take_cues().keys(),
        ["base:frost_cast"],
        "the presser's machine plays its own cue at once, and not the block's"
    );
    support::until_answered(&mut server, &mut presser, &mut [&mut other]);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 2 * LATENCY + 10)
        .unwrap();
    assert_eq!(held(&mut server, me, PUBLIC), [1]);
    assert_eq!(
        heard(&mut server, &other, "base:hook_thunk"),
        1,
        "the other player hears the block's cue, once: {:#?}",
        other.sound_events()
    );
    assert_eq!(
        heard(&mut server, &other, "base:frost_cast"),
        1,
        "and the presser's own cue, once, from the server (the others hear the server's)"
    );
    assert_eq!(
        (
            heard(&mut server, presser.client(), "base:frost_cast"),
            heard(&mut server, presser.client(), "base:hook_thunk")
        ),
        (0, 1),
        "the presser is not sent its own cue again, and hears the block's as anyone in \
         range does"
    );
    let thunk = server.sound_event_id("base:hook_thunk").unwrap().unwrap();
    let event = other
        .sound_events()
        .iter()
        .find(|s| s.event == thunk)
        .unwrap();
    assert!(
        event.at.is_some(),
        "it is at the point the aim hit: {event:?}"
    );
    assert!(
        presser.take_cues().played.is_empty(),
        "the presser's machine played nothing more of its own"
    );
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// A setting that names an asset the player's machine knows (a sound here) reads as
/// tuned in a predicted handler, on both machines, outside `server { }` and inside
/// it: the engine answers an asset's key alike on both since its second wave.
/// (Until then this test pinned the gap: the setting read as its declared default.)
#[test]
fn a_tuned_asset_setting_reads_as_tuned_in_predicted_code() {
    const PUBLIC: &str = "patina-probes:tuned--public";
    const SETTINGS: &str = "patina-probes:tuned--settings";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["patina-probes:tuned", PUBLIC, SETTINGS]);
    let (mut other, _) = another_player(&mut server, &mut presser);
    support::watch(&mut server, &mut presser, &mut [&mut other]);
    presser.take_cues();

    // Tune `thud` on the presser's body from the frost cast to the hook's thunk.
    let before = support::part(&mut server, me, SETTINGS);
    let thunk = server.sound_event_id("base:hook_thunk").unwrap().unwrap();
    support::set_setting(
        &mut server,
        me,
        SETTINGS,
        0,
        manifold_engine::dyn_value::DynScalar::RegistryRef(thunk),
    );
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_ne!(
        support::part(&mut server, me, SETTINGS),
        before,
        "the setting is tuned on the server"
    );

    presser.press("patina-probes:tuned").unwrap();
    assert_eq!(shown(&presser, PUBLIC), [1]);
    assert_eq!(
        presser.take_cues().keys(),
        ["base:hook_thunk"],
        "the presser plays the tuned thunk, not the declared default"
    );
    support::until_answered(&mut server, &mut presser, &mut [&mut other]);
    server
        .step_with_pressers(&mut [&mut other], &mut [&mut presser], 2 * LATENCY + 10)
        .unwrap();
    assert_eq!(
        (
            heard(&mut server, &other, "base:frost_cast"),
            heard(&mut server, &other, "base:hook_thunk")
        ),
        (0, 2),
        "the other player hears the tuned thunk twice: the server's copy of the \
         presser's cue, and the block's own"
    );
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// `predicted on release(action, held: time)`: linked and never run until here. The
/// presser's machine and the server run it for the same input tick and agree on how
/// long the action was held.
#[test]
fn a_predicted_release_agrees_on_both_machines() {
    const PUBLIC: &str = "patina-probes:releaser--public";
    const CHARGE: &str = "patina-probes:charge";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&["patina-probes:releaser", PUBLIC]);
    support::watch(&mut server, &mut presser, &mut []);
    let tick = 1.0 / f64::from(support::tick_rate(&mut server));
    // releases, then last_held as a float of seconds.
    let read = |bytes: &[u8]| {
        let mut at = 0;
        (
            support::int_at(bytes, &mut at),
            support::f64_at(bytes, &mut at),
        )
    };
    assert_eq!(
        read(&support::presser_part(&presser, PUBLIC).unwrap()),
        (0, 0.0)
    );

    let hold_then_release = |server: &mut Server, presser: &mut Presser, ticks: u32| {
        for _ in 0..ticks {
            presser.hold(&[CHARGE]).unwrap();
            server
                .step_with_pressers(&mut [], &mut [presser], 1)
                .unwrap();
        }
        assert_eq!(
            read(&support::presser_part(presser, PUBLIC).unwrap()).0,
            read(&support::part(server, me, PUBLIC)).0,
            "held, not let go: no release yet on either machine"
        );
        presser.idle();
        // The release's own input tick ran the handler here already.
        let at_once = read(&support::presser_part(presser, PUBLIC).unwrap());
        support::until_answered(server, presser, &mut []);
        server
            .step_with_pressers(&mut [], &mut [presser], 2 * LATENCY + 4)
            .unwrap();
        let on_server = read(&support::part(server, me, PUBLIC));
        assert_eq!(
            at_once, on_server,
            "the presser's machine, at once, and the server agree"
        );
        assert_eq!(
            read(&support::presser_part(presser, PUBLIC).unwrap()),
            on_server
        );
        on_server
    };
    let (releases, short) = hold_then_release(&mut server, &mut presser, 12);
    assert_eq!(releases, 1, "one release");
    let (releases, long) = hold_then_release(&mut server, &mut presser, 24);
    assert_eq!(releases, 2);
    assert!(short > 0.0, "it was held a while: {short}");
    assert!(
        ((long - short) - 12.0 * tick).abs() < 1e-9,
        "twelve ticks longer held is twelve ticks more: {short} s then {long} s"
    );
    assert!(
        (short - 12.0 * tick).abs() <= tick + 1e-9,
        "twelve ticks, give or take the tick it is counted from: {short} s"
    );
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}

/// A call through a trait inside `server { }` of a predicted handler is the server's,
/// as in a server handler (the owner's decision, 2026-12-04): the presser's body is
/// a `Cell` that offers `Chargeable`, and its `Charger` charges every one near. The
/// presser's machine counts the cast at once and skips the block; the server charges
/// the cell, and the presser's machine is sent it.
#[test]
fn a_server_block_calls_through_a_trait() {
    const CASTS: &str = "patina-probes:charger--public";
    const CHARGES: &str = "patina-probes:cell--public";
    let Rig {
        mut server,
        mut presser,
        me,
        _tmp,
    } = rig(&[
        "patina-probes:charger",
        CASTS,
        "patina-probes:cell",
        CHARGES,
    ]);
    support::watch(&mut server, &mut presser, &mut []);

    presser.press("patina-probes:recharge").unwrap();
    assert_eq!(shown(&presser, CASTS), [1], "the cast, at once");
    assert_eq!(shown(&presser, CHARGES), [0], "the block is the server's");
    support::until_answered(&mut server, &mut presser, &mut []);
    assert_eq!(held(&mut server, me, CASTS), [1]);
    assert_eq!(
        held(&mut server, me, CHARGES),
        [1],
        "the server called through the trait"
    );
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 2 * LATENCY + 4)
        .unwrap();
    assert_eq!(shown(&presser, CHARGES), [1], "and sent it");
    support::quiet(&mut presser);
    no_problems(&mut server);
    server.shutdown().unwrap();
}
