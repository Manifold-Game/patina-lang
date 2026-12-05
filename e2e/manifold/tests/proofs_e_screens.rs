//! Decided rules of requests and screens that only a running engine shows
//! (decision-proofs, unit r5/proofs-e2e), on the test mod `tests/mods/patina-proofs-e`
//! (`scripts/screens.pta`):
//!
//! - `a_request_is_rate_limited_and_reaches_only_a_near_entity_or_one_with_a_screen_open`:
//!   five requests a second, the sixth refused, more again a second later; a desk 20 m
//!   off refuses one until its screen, opened by its use, is open for the sender, and
//!   again once it closes; a `pub fn` is no request. The close is heard on the desk.
//! - `a_request_that_does_not_decode_is_dropped_and_marked_handled`: a request whose
//!   values aren't the handler's runs nothing, fails nothing, says so in the mod's log
//!   as a warning, and the next request in the same tick runs.
//! - `the_worlds_screen_opens_for_everyone_and_its_close_is_heard_on_the_world`:
//!   `world.open_screen` opens the world's screen for the player, a run that fails after
//!   opening it opens nothing, and its close is heard by the world's component.
//! - `a_realms_screen_close_is_heard_on_the_realms_carrier`: a realm component opens the
//!   realm's screen for the player who asks, and its close is heard by the realm's
//!   component on the realm's carrier (the owner's decision of 2026-12-05).

mod proofs_e_rig;
mod support;

use proofs_e_rig::{int, rig};

/// The desk's synced part: asks, total, opens, closes.
fn desk(r: &mut proofs_e_rig::Rig, e: u64) -> Vec<i64> {
    r.ints(e, "desk--public")
}

#[test]
fn a_request_is_rate_limited_and_reaches_only_a_near_entity_or_one_with_a_screen_open() {
    let mut r = rig();
    let near = r.spawn("desk", 2.0);
    let far = r.spawn("desk", 20.0);
    r.ticks(4);
    let ada = r.ada();
    // Five in one second, the sixth refused.
    for n in 1..=5 {
        r.request(ada, near, "desk", "ask", int(n), false)
            .unwrap_or_else(|e| panic!("request {n} taken: {e}"));
    }
    let sixth = r.request(ada, near, "desk", "ask", int(6), false);
    assert!(
        sixth.as_ref().is_err_and(|e| e.contains("TooFast")),
        "the sixth in a second is refused: {sixth:?}"
    );
    r.ticks(4);
    assert_eq!(desk(&mut r, near)[..2], [5, 15], "five ran");
    r.play(1.2);
    r.request(ada, near, "desk", "ask", int(10), false)
        .expect("a second later, taken again");
    r.ticks(4);
    assert_eq!(desk(&mut r, near)[..2], [6, 25]);
    // Out of use range.
    let out = r.request(ada, far, "desk", "ask", int(1), false);
    assert!(
        out.as_ref().is_err_and(|e| e.contains("OutOfRange")),
        "a desk 20 m off is out of range: {out:?}"
    );
    // Its screen, opened by its use, lets requests reach it from afar.
    support::use_entity(&mut r.server, r.body, far);
    r.ticks(4);
    let uuid = r.uuid();
    assert!(r.screen_open(uuid, "desk"), "the desk's screen is open");
    assert_eq!(desk(&mut r, far)[2], 1, "opened once");
    r.request(ada, far, "desk", "ask", int(7), false)
        .expect("with its screen open, taken from afar");
    // A screen's values: a list of one `U32` (1), 1.
    r.request(ada, far, "desk", "ask", vec![1, 1, 1], true)
        .expect("and from its screen");
    r.ticks(4);
    assert_eq!(desk(&mut r, far)[..2], [2, 8]);
    // A pub fn is no request.
    let poke = r.request(ada, far, "desk", "poke", vec![], true);
    assert!(
        poke.as_ref().is_err_and(|e| e.contains("NotDeclared")),
        "a pub fn is never reachable from a screen: {poke:?}"
    );
    // Closed, the screen is heard on the desk, and the desk is out of reach again.
    assert!(r.close_screen(uuid, "desk"));
    r.ticks(4);
    assert_eq!(
        desk(&mut r, far),
        [2, 8, 1, 1],
        "the close heard on the desk's component"
    );
    let again = r.request(ada, far, "desk", "ask", int(1), false);
    assert!(
        again.as_ref().is_err_and(|e| e.contains("OutOfRange")),
        "{again:?}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_request_that_does_not_decode_is_dropped_and_marked_handled() {
    let mut r = rig();
    let d = r.spawn("desk", 2.0);
    r.ticks(4);
    let ada = r.ada();
    // Too few values, then bytes left over, then a good one, all in one tick.
    r.request(ada, d, "desk", "ask", vec![], false)
        .expect("the engine doesn't read the values");
    let mut long = int(3);
    long.push(9);
    r.request(ada, d, "desk", "ask", long, false).unwrap();
    r.request(ada, d, "desk", "ask", int(4), false).unwrap();
    r.ticks(4);
    assert_eq!(
        desk(&mut r, d)[..2],
        [1, 4],
        "the two that don't decode ran nothing; the next one ran"
    );
    r.no_problems();
    let log = r.log();
    eprintln!("the mod's log: {log:#?}");
    let warned: Vec<_> = log.iter().filter(|l| l.0 == "Warn").collect();
    assert_eq!(warned.len(), 2, "a warning each: {log:#?}");
    r.play(1.0);
    assert_eq!(desk(&mut r, d)[..2], [1, 4], "and they never run later");
    r.server.shutdown().unwrap();
}

#[test]
fn the_worlds_screen_opens_for_everyone_and_its_close_is_heard_on_the_world() {
    let mut r = rig();
    let carrier = r.world_carrier();
    let ada = r.ada();
    let uuid = ada.1;
    // [opens, closes]
    assert_eq!(r.ints(carrier, "hall--public"), [0, 0]);
    // A run that opens it, then fails: nothing opens.
    r.request(ada, carrier, "hall", "show", int(1), false)
        .unwrap();
    r.ticks(4);
    assert!(
        !r.screen_open(uuid, "hall"),
        "the failed run opened nothing"
    );
    assert_eq!(r.ints(carrier, "hall--public"), [0, 0], "and was undone");
    assert_eq!(r.notices().len(), 1, "{:#?}", r.notices());
    r.request(ada, carrier, "hall", "show", int(0), false)
        .unwrap();
    r.ticks(4);
    assert!(r.screen_open(uuid, "hall"), "the world's screen is open");
    assert_eq!(r.ints(carrier, "hall--public"), [1, 0]);
    assert!(r.close_screen(uuid, "hall"));
    r.ticks(4);
    assert_eq!(
        r.ints(carrier, "hall--public"),
        [1, 1],
        "its close heard on the world's carrier"
    );
    assert_eq!(r.notices().len(), 1, "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}

#[test]
fn a_realms_screen_close_is_heard_on_the_realms_carrier() {
    let mut r = rig();
    let carrier = support::realm_carrier(&mut r.server);
    let world = r.world_carrier();
    let ada = r.ada();
    let uuid = ada.1;
    // [opens, closes]
    assert_eq!(r.ints(carrier, "lodge--public"), [0, 0]);
    r.request(ada, carrier, "lodge", "show", Vec::new(), false)
        .unwrap();
    r.ticks(4);
    assert!(r.screen_open(uuid, "lodge"), "the realm's screen is open");
    assert_eq!(r.ints(carrier, "lodge--public"), [1, 0]);
    assert!(r.close_screen(uuid, "lodge"));
    r.ticks(4);
    assert_eq!(
        r.ints(carrier, "lodge--public"),
        [1, 1],
        "its close heard on the realm's carrier"
    );
    // The world's hall heard nothing of it.
    assert_eq!(r.ints(world, "hall--public"), [0, 0]);
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
