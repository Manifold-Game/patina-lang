//! Decided rules of calls on another entity and components added at run time that only
//! a running engine shows (decision-proofs, unit r5/proofs-e2e), on the test mod
//! `tests/mods/patina-proofs-e` (`scripts/calls.pta`):
//!
//! - `a_failed_call_on_another_entity_leaves_both_as_they_were`: a caller calls a
//!   callee's `pub fn`, which changes the callee and the caller's entity, then fails;
//!   the caller handles the failure: neither entity keeps the call's changes, and the
//!   caller's own before and after stand. The same call that succeeds keeps them.
//! - `a_component_added_in_a_run_that_fails_is_undone`: `entity.add(Extra)` in a run
//!   that fails adds nothing; in one that succeeds it adds the component, and adding it
//!   again does nothing.

mod proofs_e_rig;
mod support;

use proofs_e_rig::{MOD, int, rig};

#[test]
fn a_failed_call_on_another_entity_leaves_both_as_they_were() {
    let mut r = rig();
    let caller = r.spawn("caller", 1.0);
    let callee = r.spawn("callee", -1.0);
    r.ticks(4);
    let ada = r.ada();
    r.request(ada, caller, "caller", "poke", int(1), false)
        .unwrap();
    r.ticks(4);
    // [before, got, failed, after]
    assert_eq!(
        r.ints(caller, "caller--public"),
        [1, 0, 1, 1],
        "the failure handled, the caller's own changes stand"
    );
    assert_eq!(
        r.ints(caller, "tally--public"),
        [0],
        "the call's change to the caller's entity was undone"
    );
    assert_eq!(
        r.ints(callee, "callee--public"),
        [0],
        "and its change to its own"
    );
    r.request(ada, caller, "caller", "poke", int(0), false)
        .unwrap();
    r.ticks(4);
    assert_eq!(r.ints(caller, "caller--public"), [2, 1, 1, 2]);
    assert_eq!(
        r.ints(caller, "tally--public"),
        [1],
        "a call that succeeds keeps both"
    );
    assert_eq!(r.ints(callee, "callee--public"), [1]);
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_component_added_in_a_run_that_fails_is_undone() {
    let mut r = rig();
    let g = r.spawn("grower", 1.0);
    r.ticks(4);
    let ada = r.ada();
    let extra = format!("{MOD}:extra--public");
    r.request(ada, g, "grower", "grow", int(1), false).unwrap();
    r.ticks(4);
    assert_eq!(r.notices().len(), 1, "the run failed: {:#?}", r.notices());
    assert!(
        support::part_or_none(&mut r.server, g, &extra).is_none(),
        "the component it added was undone"
    );
    assert_eq!(r.ints(g, "grower--public"), [0]);
    r.request(ada, g, "grower", "grow", int(0), false).unwrap();
    r.ticks(4);
    assert_eq!(
        support::part_or_none(&mut r.server, g, &extra).map(|b| support::ints(&b)),
        Some(vec![1]),
        "a run that succeeds adds it"
    );
    r.request(ada, g, "grower", "grow", int(0), false).unwrap();
    r.ticks(4);
    assert_eq!(
        r.ints(g, "grower--public"),
        [2],
        "adding it again does nothing"
    );
    assert_eq!(r.notices().len(), 1, "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
