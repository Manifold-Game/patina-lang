//! Decided rules of the engine's caps on a run, amounts paid in one tick, the script
//! log and replays, that only a running engine shows (decision-proofs, unit
//! r5/proofs-e2e), on the test mod `tests/mods/patina-proofs-e` (`scripts/caps.pta`):
//!
//! - `two_buyers_paying_one_seller_in_one_tick_both_succeed`: ada and bob each pay the
//!   same stall five chips from their purses, in the same tick.
//! - `a_run_making_more_than_4096_amount_ops_fails_at_the_call`: a till churned 1,000
//!   times (2,000 ops) is fine; 2,100 times (4,200 ops) fails the run, undone.
//! - `an_events_words_and_a_ticks_raises_are_capped`: an event's words past 4,096
//!   bytes, a tick's 4,097th raise and a tick's raises past 1 MiB each fail the run;
//!   a hundred small raises don't.
//! - `a_line_printed_by_a_run_that_fails_stays_in_the_log_marked_undone`.
//! - `a_saved_world_served_twice_draws_the_same`: a dicer drawing from a range draws
//!   the same when the same saved world is served twice.
//! - `draws_and_now_replay_the_same`: a dicer drawing from a range and a stamp reading
//!   `now()`, recorded and re-simulated: every tick verifies.
//! - `a_mod_holds_at_most_32_running_cooldowns_on_one_entity`: server code starting
//!   32 cooldowns on a placed charger holds them all; a 33rd is not started and is a
//!   problem of the mod's, naming the most.

mod proofs_e_rig;
mod support;

use proofs_e_rig::{int, join, rig, rig_with};

#[test]
fn two_buyers_paying_one_seller_in_one_tick_both_succeed() {
    let mut r = rig_with(&["patina-proofs-e:purse"], &[], &[]);
    let (mut bob, bob_peer, bob_body) = join(&mut r.server, "bob");
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 10)
        .unwrap();
    let stall = r.spawn("stall", 1.0);
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 4)
        .unwrap();
    let ada_body = r.body;
    assert_eq!(r.ints(ada_body, "purse--public"), [1, 100], "ada's purse");
    assert_eq!(r.ints(bob_body, "purse--public"), [1, 100], "bob's purse");
    let ada = r.ada();
    let bob_sender = r.sender(bob_peer);
    // Both in the same tick.
    r.request(ada, stall, "stall", "buy", vec![], false)
        .unwrap();
    r.request(bob_sender, stall, "stall", "buy", vec![], false)
        .unwrap();
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 1)
        .unwrap();
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 3)
        .unwrap();
    assert_eq!(
        r.ints(stall, "stall--public")[0],
        2,
        "both sales went through"
    );
    assert_eq!(r.ints(ada_body, "purse--public"), [1, 95]);
    assert_eq!(r.ints(bob_body, "purse--public"), [1, 95]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_run_making_more_than_4096_amount_ops_fails_at_the_call() {
    let mut r = rig();
    let stall = r.spawn("stall", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, stall, "stall", "churn", int(1000), false)
        .unwrap();
    r.ticks(4);
    assert_eq!(r.ints(stall, "stall--public"), [0, 1000], "2,000 ops run");
    r.no_problems();
    r.request(ada, stall, "stall", "churn", int(2100), false)
        .unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("past the cap: {n:#?}");
    assert_eq!(n.len(), 1, "4,200 ops fail the run: {n:#?}");
    assert!(n[0].contains("too-many-ops"), "at the call: {n:#?}");
    assert_eq!(
        r.ints(stall, "stall--public"),
        [0, 1000],
        "and the run is undone"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn an_events_words_and_a_ticks_raises_are_capped() {
    let mut r = rig();
    let s = r.spawn("shouter", 1.0);
    r.ticks(4);
    let ada = r.ada();
    // Each shout in a tick of its own: how many it raised (undone with a failed run),
    // and how many times the shout failed and the engine told of the tick's cap.
    let shout = |r: &mut proofs_e_rig::Rig, size: i64, times: i64| {
        let mut args = int(size);
        args.extend(int(times));
        r.request(ada, s, "shouter", "shout", args, false).unwrap();
        r.ticks(3);
        let f = r.failures();
        eprintln!("shout({size}, {times}): {f:#?}");
        let count = |words: &str| {
            f.iter()
                .filter(|(n, _)| n.contains(words))
                .map(|(_, c)| *c)
                .sum::<u32>()
        };
        (
            r.ints(s, "shouter--public")[0],
            count("Shouter.request shout failed at scripts/caps.pta:61:13"),
            count("raised more script events than a mod may in one tick"),
        )
    };
    assert_eq!(
        shout(&mut r, 10, 100),
        (100, 0, 0),
        "a hundred small raises"
    );
    assert_eq!(
        shout(&mut r, 5000, 1),
        (100, 1, 0),
        "an event's words past 4,096 bytes fail the run at the raise"
    );
    assert_eq!(
        shout(&mut r, 3000, 400),
        (100, 2, 1),
        "a tick's raises past 1 MiB fail the run at the raise"
    );
    assert_eq!(
        shout(&mut r, 10, 4097),
        (100, 3, 2),
        "a tick's 4,097th raise fails the run at the raise"
    );
    assert_eq!(shout(&mut r, 10, 4096), (4196, 3, 2), "its 4,096th doesn't");
    r.server.shutdown().unwrap();
}

#[test]
fn a_line_printed_by_a_run_that_fails_stays_in_the_log_marked_undone() {
    let mut r = rig();
    let t = r.spawn("talker", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, t, "talker", "talk", int(1), false).unwrap();
    r.ticks(4);
    assert_eq!(r.notices().len(), 1, "the run failed");
    assert_eq!(r.ints(t, "talker--public"), [0], "and was undone");
    r.request(ada, t, "talker", "talk", int(0), false).unwrap();
    r.ticks(4);
    let lines: Vec<_> = r
        .log_undone()
        .into_iter()
        .filter(|(m, _)| m.contains("talking"))
        .collect();
    eprintln!("{lines:#?}");
    assert_eq!(
        lines,
        [
            ("talking 0".to_string(), true),
            ("talking 0".to_string(), false)
        ],
        "the failed run's line stays, marked undone"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_mod_holds_at_most_32_running_cooldowns_on_one_entity() {
    let mut r = rig();
    let c = r.spawn("charger", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, c, "charger", "charge", int(32), false)
        .unwrap();
    r.ticks(4);
    r.request(ada, c, "charger", "count", int(33), false)
        .unwrap();
    r.ticks(4);
    // [started, running]
    assert_eq!(r.ints(c, "charger--public"), [32, 32], "32 run at once");
    r.no_problems();
    // A 33rd, by another name: past the most one mod holds on one entity.
    r.request(ada, c, "charger", "charge", int(33), false)
        .unwrap();
    r.ticks(4);
    r.request(ada, c, "charger", "count", int(33), false)
        .unwrap();
    r.ticks(4);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(
        r.ints(c, "charger--public"),
        [65, 32],
        "the 33rd was not started"
    );
    assert_eq!(n.len(), 1, "the start past the most is a problem: {n:#?}");
    assert!(
        n[0].contains("charge_32") && n[0].contains("32"),
        "it names the cooldown and the most: {n:#?}"
    );
    r.server.shutdown().unwrap();
}

/// Copy the folder `from` to `to`, all of it.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn a_saved_world_served_twice_draws_the_same() {
    let mut r = rig();
    let dicer = r.spawn("dicer", 1.0);
    let id = r.durable(dicer);
    let kept = tempfile::tempdir().unwrap();
    // The saved world, kept before anything is drawn in it.
    let mut r = r.restart_with(|dir| copy_dir(&dir.join("saves"), kept.path()));
    let draws = |r: &mut proofs_e_rig::Rig| {
        r.play(7.0);
        let dicer = r.by_id(id).expect("the dicer");
        support::ints(&r.bytes(dicer, "dicer--public"))
    };
    let a = draws(&mut r);
    // The same saved world, served again.
    let mut r = r.restart_with(|dir| {
        std::fs::remove_dir_all(dir.join("saves")).unwrap();
        copy_dir(kept.path(), &dir.join("saves"));
    });
    let b = draws(&mut r);
    eprintln!("{a:?} {b:?}");
    // A list: its length (zigzag), then its draws.
    assert_eq!(a[0], 3, "six draws: {a:?}");
    assert!(a[1..].iter().all(|d| (1..1000).contains(d)), "{a:?}");
    assert_eq!(a, b, "the draws are seeded by the world");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn draws_and_now_replay_the_same() {
    let mut r = rig();
    r.ticks(2);
    r.server
        .replay_start("proofs-e-draws", Default::default(), false)
        .expect("recording starts");
    let dicer = r.spawn("dicer", 1.0);
    let stamp = r.spawn("stamp", -1.0);
    r.play(7.0);
    let b = r.bytes(dicer, "dicer--public");
    let draws = support::ints(&b);
    eprintln!(
        "draws {draws:?}, stamp {:?}",
        r.ints(stamp, "stamp--public")
    );
    let recording = r.server.replay_stop().expect("the recording");
    let outcome = r.server.replay_verify(recording);
    eprintln!("verify: {outcome:?}");
    assert!(outcome.is_ok(), "every recorded tick verifies: {outcome:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}
