//! Decided rules of waiting that only a running engine shows (decision-proofs, unit
//! r5/proofs-e2e), on the test mod `tests/mods/patina-proofs-e` (`scripts/waits.pta`):
//!
//! - `a_handler_that_waits_is_paused_through_a_reload_and_a_save`: `on ring` waits 6s;
//!   a live edit of the mod and a save and restart while it waits leave it paused, and
//!   it finishes once, its first lines never run again.
//! - `moments_are_saved_as_absolute_times_and_now_is_fixed_for_a_run`: a `Moment` kept
//!   in a var across a restart reads the real time the server was off; `now()` read
//!   twice around a long loop in one run is the same moment.
//! - `a_paused_game_pauses_waits` (ignored: the rule is not built): `/time freeze`
//!   pauses the game, and with it a 10s wait and a timer; `/time resume` lets them go
//!   on. The engine pauses only the world clock today.
//! - `on_load_runs_only_for_a_component_that_lost_a_call`: a reload that loses nothing
//!   runs no `on load`; one that changes a paused call's fields and what its wait keeps
//!   drops the call, and `on load` finds its `Task?` var still holding it, and
//!   cancelling it does nothing.
//! - `a_call_carries_on_in_new_code_once_its_functions_match_again`: a call paused in
//!   a function whose wait an edit changed finishes that function on the old code,
//!   and from its next wait, in a function the edit left alone, runs the new code.

mod proofs_e_rig;
mod support;

use proofs_e_rig::rig;

#[test]
fn a_handler_that_waits_is_paused_through_a_reload_and_a_save() {
    let mut r = rig();
    let ringer = r.spawn("ringer", 2.0);
    r.play(2.5);
    assert_eq!(r.ints(ringer, "ringer--public"), [1, 0], "rung, waiting");
    let id = r.durable(ringer);
    // A live edit of the mod, which leaves the handler alone.
    r.edit("waits.pta", |s| {
        s.replace(
            "    on every 1s {\n        beats += 1\n    }",
            "    on every 1s {\n        beats += 2\n    }",
        )
    });
    r.play(2.0);
    assert_eq!(
        r.ints(ringer, "ringer--public"),
        [1, 0],
        "still waiting after the reload"
    );
    r.no_problems();
    let mut r = r.restart_after(std::time::Duration::from_secs(1));
    let ringer = r.by_id(id).expect("the ringer was saved");
    assert_eq!(
        r.ints(ringer, "ringer--public"),
        [1, 0],
        "restored, waiting"
    );
    r.play(4.0);
    assert_eq!(
        r.ints(ringer, "ringer--public"),
        [1, 1],
        "the handler finished once, after the restart, and never began again"
    );
    r.play(3.0);
    assert_eq!(r.ints(ringer, "ringer--public"), [1, 1]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The stamp's synced part: the real seconds since its start by its kept moment, and
/// its runs in which `now()` read twice was the same and differed.
fn stamp(r: &mut proofs_e_rig::Rig, e: u64) -> (f64, i64, i64) {
    let b = r.bytes(e, "stamp--public");
    let mut at = 0;
    let since = support::f64_at(&b, &mut at);
    let same = support::int_at(&b, &mut at);
    (since, same, support::int_at(&b, &mut at))
}

#[test]
fn moments_are_saved_as_absolute_times_and_now_is_fixed_for_a_run() {
    let mut r = rig();
    let s = r.spawn("stamp", 2.0);
    r.play(3.5);
    let before = stamp(&mut r, s);
    assert!(before.1 >= 2, "its timer ran: {before:?}");
    assert_eq!(before.2, 0, "now() is one moment through a run: {before:?}");
    let id = r.durable(s);
    // The stepped server's clock is anchored on the machine clock at boot and runs on
    // with its ticks (faster than real time here), so a kept moment read after the
    // restart is at least the time the server was off past it; one kept as play time
    // would read about the play since (some 6 seconds).
    let off = std::time::Duration::from_secs(8);
    let mut r = r.restart_after(off);
    let s = r.by_id(id).expect("the stamp was saved");
    r.play(2.5);
    let back = stamp(&mut r, s);
    eprintln!("before {before:?}, back {back:?}");
    assert!(
        back.0 >= off.as_secs_f64(),
        "the kept moment is an absolute time: the real time the server was off counts: \
         {before:?} {back:?}"
    );
    assert!(back.1 > before.1, "{back:?}");
    assert_eq!(back.2, 0, "now() is one moment through a run: {back:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
#[ignore = "not built: `/time freeze` pauses the world clock alone; the server runs waits and timers on"]
fn a_paused_game_pauses_waits() {
    let mut r = rig();
    let s = r.spawn("sleeper", 2.0);
    r.play(3.0);
    let [waited, beats] = r.ints(s, "sleeper--public")[..] else {
        panic!("the sleeper's part")
    };
    assert_eq!(waited, 0);
    assert!(beats >= 2, "{beats}");
    r.player.send_console("/time freeze");
    r.play(1.0);
    let paused = r.ints(s, "sleeper--public");
    // Paused for longer than the wait has left.
    r.play(12.0);
    let still = r.ints(s, "sleeper--public");
    let said: Vec<String> = r
        .player
        .console()
        .iter()
        .map(|c| format!("{c:?}"))
        .collect();
    eprintln!("paused {paused:?}, still {still:?}; console {said:#?}");
    assert!(
        said.iter().any(|c| c.contains("Simulation paused")),
        "the game is paused: {said:#?}"
    );
    assert_eq!(
        still, paused,
        "a paused game pauses the wait and the timer: {paused:?} {still:?}"
    );
    r.player.send_console("/time resume");
    r.play(9.0);
    let on = r.ints(s, "sleeper--public");
    assert_eq!(on[0], 1, "resumed, the wait goes on to its end: {on:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn on_load_runs_only_for_a_component_that_lost_a_call() {
    let mut r = rig();
    let l = r.spawn("loader", 2.0);
    r.play(2.0);
    // [loads, finished, held, marks]
    assert_eq!(r.ints(l, "loader--public"), [0, 0, 0, 1]);
    // An edit that loses nothing: a timer's body.
    r.edit("waits.pta", |s| {
        s.replace("        marks = 1\n", "        marks = 2\n")
    });
    r.play(1.5);
    assert_eq!(
        r.ints(l, "loader--public"),
        [0, 0, 0, 2],
        "the new code runs, and no `on load`: nothing was lost"
    );
    r.no_problems();
    // An edit that changes the paused call's fields and what its wait keeps.
    r.edit("waits.pta", |s| {
        s.replace(
            "    sync var marks = 0\n",
            "    sync var marks = 0\n    sync var extra = 0\n",
        )
        .replace(
            "        wait 8s\n        finished += 1\n",
            "        let k = 1\n        wait 8s\n        finished += k\n",
        )
    });
    r.play(1.0);
    let after = r.ints(l, "loader--public");
    assert_eq!(
        &after[..3],
        [1, 0, 1],
        "`on load` ran once, and its `Task?` var still held the lost call: {after:?}"
    );
    r.no_problems();
    r.play(10.0);
    assert_eq!(
        r.ints(l, "loader--public")[..3],
        [1, 0, 1],
        "the lost call never finished, and cancelling it did nothing"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_call_carries_on_in_new_code_once_its_functions_match_again() {
    let mut r = rig();
    let n = r.spawn("nested", 2.0);
    r.play(1.5);
    assert_eq!(r.ints(n, "nested--public"), [0, 0], "paused in inner");
    r.edit("waits.pta", |s| {
        s.replace(
            "    fn inner() {\n        wait 3s\n",
            "    fn inner() {\n        wait 5s\n",
        )
        .replace("        return 1\n", "        return 2\n")
    });
    r.play(2.5);
    assert_eq!(
        r.ints(n, "nested--public"),
        [1, 0],
        "inner finished on the old code (its 3s), and the rest of that run is the old code's"
    );
    r.play(4.5);
    assert_eq!(
        r.ints(n, "nested--public"),
        [1, 2],
        "after outer's wait, which the edit left alone, the new code runs"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}
