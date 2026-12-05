//! Decided rules of runs that fail, which only a running engine shows (decision-proofs,
//! unit r6/proofs-1), on the test mod `tests/mods/patina-proofs-f`
//! (`scripts/runs.pta`):
//!
//! - `a_gone_reference_fails_the_run_at_its_line`: a thing spawned and kept across a
//!   wait, despawned while the call waits, fails the run at the line that uses it; the
//!   stretch after the wait is undone. One not despawned is used and the call ends.
//! - `a_move_stays_when_the_run_fails_after_it`: a player moved, then the run fails:
//!   the move stays, the run's var is undone.
//! - `a_stretch_out_of_fuel_is_undone_to_its_wait_and_cancelled_there`: a paused
//!   call's stretch runs out of fuel: undone back to its last wait, then resumed once
//!   more only to stop, its defer run.
//! - `a_cancel_that_runs_out_of_fuel_too_is_dropped`: the same with a defer that
//!   runs out of fuel too: the call is dropped and the problem says so.

mod proofs_f_rig;
mod support;

use proofs_f_rig::rig;

#[test]
fn a_gone_reference_fails_the_run_at_its_line() {
    let mut r = rig();
    let text = std::fs::read_to_string(
        support::repo().join("tests/mods/patina-proofs-f/scripts/runs.pta"),
    )
    .unwrap();
    let line = support::line_of(&text, "let p = foe.position");
    // Kept and still there: the call reads it and ends.
    let k = r.spawn("keeper", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, k, "keeper", "keep", vec![], false).unwrap();
    r.play(3.0);
    assert_eq!(r.ints(k, "keeper--public"), [3], "used after the wait");
    r.no_problems();

    // Kept, then gone while the call waits.
    let k2 = r.spawn("keeper", -1.0);
    r.ticks(4);
    let before: Vec<u64> = r
        .carrying("patina-proofs-f:dummy--public")
        .into_iter()
        .map(|(e, _)| e)
        .collect();
    r.request(ada, k2, "keeper", "keep", vec![], false).unwrap();
    r.ticks(4);
    let dummies: Vec<u64> = r
        .carrying("patina-proofs-f:dummy--public")
        .into_iter()
        .map(|(e, _)| e)
        .filter(|e| !before.contains(e))
        .collect();
    assert_eq!(dummies.len(), 1, "the second keeper's thing: {dummies:?}");
    assert_eq!(r.ints(k2, "keeper--public"), [1], "waiting");
    r.despawn(dummies[0]);
    r.play(3.0);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(n.len(), 1, "one failed run: {n:#?}");
    assert!(
        n[0].contains(&format!("runs.pta:{line}:")),
        "at the line that uses it ({line}): {n:#?}"
    );
    assert_eq!(
        r.ints(k2, "keeper--public"),
        [1],
        "the stretch after the wait undone"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_move_stays_when_the_run_fails_after_it() {
    let mut r = rig();
    let m = r.spawn("mover", 1.0);
    r.ticks(4);
    let from = support::position(&mut r.server, r.body);
    let at = support::position(&mut r.server, m);
    let ada = r.ada();
    r.request(ada, m, "mover", "go", vec![], false).unwrap();
    r.ticks(10);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(n.len(), 1, "the run failed: {n:#?}");
    assert_eq!(r.ints(m, "mover--public"), [0], "its var undone");
    let now = support::position(&mut r.server, r.body);
    eprintln!("from {from:?} to {now:?}, the mover at {at:?}");
    assert!(
        (now.x - (at.x + 6.0)).abs() < 0.75 && (now.z - at.z).abs() < 0.75,
        "the move stayed: from {from:?} to {now:?}, asked {:?}",
        at + glam::Vec3::new(6.0, 0.0, 0.0)
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_stretch_out_of_fuel_is_undone_to_its_wait_and_cancelled_there() {
    let mut r = rig();
    let b = r.spawn("burner", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, b, "burner", "burn", vec![], false).unwrap();
    r.play(3.0);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert!(!n.is_empty(), "the stretch ran out of fuel: {n:#?}");
    // [stage, cleaned]
    assert_eq!(
        r.ints(b, "burner--public"),
        [1, 1],
        "undone back to the wait, and its defer ran at the cancel"
    );
    assert!(
        support::tasks(&mut r.server, proofs_f_rig::MOD).is_empty(),
        "the call ended"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_cancel_that_runs_out_of_fuel_too_is_dropped() {
    let mut r = rig();
    let s = r.spawn("stuck", 1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, s, "stuck", "burn", vec![], false).unwrap();
    r.play(4.0);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert!(
        n.len() >= 2,
        "the stretch and its cancel both failed: {n:#?}"
    );
    assert!(
        n.iter().any(|w| w.contains("dropped")),
        "the problem says the call was dropped: {n:#?}"
    );
    assert_eq!(r.ints(s, "stuck--public"), [1], "undone back to the wait");
    assert!(
        support::tasks(&mut r.server, proofs_f_rig::MOD).is_empty(),
        "the call is gone"
    );
    r.server.shutdown().unwrap();
}
