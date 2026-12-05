//! Decided rules of worlds, refusals, teams and waits only a running engine shows
//! (decision-proofs, unit r7/proofs-3), on the test mod `tests/mods/patina-r7-proofs-3`
//! (`scripts/world.pta`).
//!
//! - `a_realms_player_component_is_its_own_copy_swapped_in_on_entering` (O8): the
//!   vault realm lists the wallet; a body in the default realm has none, a body sent to
//!   the vault has the vault's own copy, which is put away on leaving and back on
//!   returning, while the badge, which no realm lists, follows the player everywhere.
//! - `an_unloaded_world_reads_none_and_refuses_edits` (O8): a cellar closed (kept,
//!   unloaded) is asked for nothing through `?.`, and a plain call on it fails the run;
//!   reopened, its watch holds the one mark made while it was open.
//! - `a_refusal_seen_only_at_the_apply_is_a_warning_and_undoes_nothing` (A2): one run
//!   sends its player into the closed cellar; the send passes at the call and is
//!   refused when it applies, after the run committed: a warning, the run's other
//!   change kept, the player where they were.
//! - `the_engine_refuses_a_team_change_by_a_mod_that_is_not_a_game_module` (M6): the
//!   mod taken off the game modules, its run that makes a team fails at the call and no
//!   team is made; back on them, the same run makes one.
//! - `an_event_raised_while_its_waiter_is_away_is_not_seen` (M2): a call on a body
//!   waits for the world's bell; rung while its player is away, it isn't heard, and the
//!   call still waits, to hear the next ring after they are back.

mod proofs_r7_3_rig;
mod support;

use proofs_r7_3_rig::{MOD, Rig, rig_with};

const BADGE: &str = "patina-r7-proofs-3:badge";
const WALLET: &str = "patina-r7-proofs-3:wallet";

/// The body of the player connected as `peer`, once it has one (it moves between
/// worlds).
fn body_of(r: &mut Rig, peer: u64) -> u64 {
    for _ in 0..400 {
        if let Some(b) = support::body_of(&mut r.server, peer) {
            return b;
        }
        r.ticks(1);
    }
    panic!("a body");
}

/// The first int of the mod's part `part` on `entity`, or `None` without the part.
fn first(r: &mut Rig, entity: u64, part: &str) -> Option<i64> {
    let b = r.bytes(entity, part);
    (!b.is_empty()).then(|| support::ints(&b)[0])
}

#[test]
fn a_realms_player_component_is_its_own_copy_swapped_in_on_entering() {
    let mut r = rig_with(&[BADGE, WALLET], &[], &[]);
    let ada = r.ada();
    let peer = r.peer;
    let body = body_of(&mut r, peer);
    assert!(
        first(&mut r, body, "badge").is_some(),
        "the badge is the experience's"
    );
    assert_eq!(
        first(&mut r, body, "wallet"),
        None,
        "the default realm doesn't list the wallet"
    );
    let ask = |r: &mut Rig, name: &str| {
        let body = body_of(r, peer);
        r.request(ada, body, "badge", name, vec![], false)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        r.ticks(20);
    };
    ask(&mut r, "earn");
    ask(&mut r, "go_vault");
    let body = body_of(&mut r, peer);
    eprintln!("in the vault: badge {:?}", r.bytes(body, "badge"));
    assert_eq!(
        first(&mut r, body, "badge"),
        Some(1),
        "the badge came along"
    );
    assert_eq!(
        first(&mut r, body, "wallet"),
        Some(0),
        "the vault's own wallet, new"
    );
    ask(&mut r, "earn");
    ask(&mut r, "earn");
    let body = body_of(&mut r, peer);
    assert_eq!(first(&mut r, body, "wallet"), Some(2));
    assert_eq!(first(&mut r, body, "badge"), Some(3));
    ask(&mut r, "go_home");
    let body = body_of(&mut r, peer);
    assert_eq!(
        first(&mut r, body, "wallet"),
        None,
        "put away on leaving the vault realm"
    );
    assert_eq!(first(&mut r, body, "badge"), Some(3));
    ask(&mut r, "earn");
    ask(&mut r, "go_vault");
    let body = body_of(&mut r, peer);
    assert_eq!(
        first(&mut r, body, "wallet"),
        Some(2),
        "the vault's copy, as it was left"
    );
    assert_eq!(first(&mut r, body, "badge"), Some(4));
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn an_unloaded_world_reads_none_and_refuses_edits() {
    let mut r = rig_with(&[], &[], &[]);
    let ada = r.ada();
    let rate = r.rate();
    let cellarer = r.spawn("cellarer", 2.0);
    let ask = |r: &mut Rig, name: &str, secs: u32| {
        r.request(ada, cellarer, "cellarer", name, vec![], false)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        r.ticks(secs * rate);
    };
    ask(&mut r, "open", 2);
    ask(&mut r, "mark", 1);
    // open_read, reread, pokes
    assert_eq!(
        r.ints(cellarer, "cellarer--public"),
        [1, 0, 0],
        "marked open"
    );
    r.no_problems();
    ask(&mut r, "close", 40);
    ask(&mut r, "peek", 1);
    r.no_problems();
    ask(&mut r, "poke", 1);
    let failed = r.failures();
    eprintln!("poke: {failed:#?}");
    assert_eq!(
        failed.len(),
        1,
        "the plain call failed its run: {failed:#?}"
    );
    assert_eq!(
        r.ints(cellarer, "cellarer--public"),
        [1, 0, 0],
        "the failed run kept nothing"
    );
    ask(&mut r, "reopen", 5);
    ask(&mut r, "read", 1);
    assert_eq!(
        r.ints(cellarer, "cellarer--public"),
        [1, 1, 0],
        "reopened, the watch holds the one mark made while it was open"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_refusal_seen_only_at_the_apply_is_a_warning_and_undoes_nothing() {
    let mut r = rig_with(&[], &[], &[]);
    let ada = r.ada();
    let rate = r.rate();
    let cellarer = r.spawn("cellarer", 2.0);
    r.request(ada, cellarer, "cellarer", "open", vec![], false)
        .expect("asked");
    r.ticks(2 * rate);
    r.request(ada, cellarer, "cellarer", "close", vec![], false)
        .expect("asked");
    r.ticks(40 * rate);
    r.no_problems();
    let body = r.body;
    r.request(ada, cellarer, "cellarer", "send_in", vec![], false)
        .expect("asked");
    r.ticks(6);
    assert!(r.alive(body), "the player's body stayed where it was");
    assert_eq!(r.world_log()[2], 1, "the run's other change was kept");
    let said = r.notices();
    eprintln!("{said:#?}");
    assert_eq!(said.len(), 1, "one problem: {said:#?}");
    assert!(
        said[0].contains("refused when it applied"),
        "the refusal at the apply: {}",
        said[0]
    );
    let undone = r.log_undone();
    assert!(undone.iter().all(|(_, u)| !u), "nothing undone: {undone:?}");
    r.server.shutdown().unwrap();
}

/// The mod on (or off) the session's game modules, whose runs hold the script host's
/// nodes (`team.manage`) by default.
fn game_module(r: &mut Rig, on: bool) {
    r.server
        .with_world(move |world| {
            let registry =
                world.resource_mut::<manifold_wasm_host_core::script_host::ScriptRegistry>();
            registry.game_modules.retain(|m| m != MOD);
            if on {
                registry.game_modules.push(MOD.to_string());
            }
        })
        .unwrap();
}

#[test]
fn the_engine_refuses_a_team_change_by_a_mod_that_is_not_a_game_module() {
    let mut r = rig_with(&[], &[], &[]);
    let ada = r.ada();
    let muster = r.spawn("muster", 2.0);
    r.ticks(4);
    game_module(&mut r, false);
    r.request(ada, muster, "muster", "make", vec![], false)
        .expect("asked");
    r.ticks(4);
    let failed = r.failures();
    eprintln!("{failed:#?}");
    assert_eq!(failed.len(), 1, "the run failed at the call: {failed:#?}");
    assert!(
        failed[0].0.contains("no permission"),
        "it says the mod has no permission: {}",
        failed[0].0
    );
    assert!(r.teams("crew").is_empty(), "no team made");
    assert_eq!(r.ints(muster, "muster--public"), [0]);
    game_module(&mut r, true);
    r.request(ada, muster, "muster", "make", vec![], false)
        .expect("asked");
    r.ticks(4);
    assert_eq!(r.teams("crew").len(), 1, "a game module's run makes one");
    assert_eq!(r.ints(muster, "muster--public"), [1]);
    r.server.shutdown().unwrap();
}

#[test]
fn an_event_raised_while_its_waiter_is_away_is_not_seen() {
    let mut r = rig_with(
        &["patina-r7-proofs-3:ear", "patina-r7-proofs-3:ear--public"],
        &[],
        &[],
    );
    let rate = r.rate();
    let ringer = r.spawn("ringer", 2.0);
    let body = r.body;
    r.ticks(2 * rate);
    // heard, waiting
    assert_eq!(r.ints(body, "ear--public"), [0, 1], "it waits");
    let ada = r.ada();
    r.request(ada, ringer, "ringer", "ring", vec![], false)
        .expect("asked");
    r.ticks(rate);
    assert_eq!(
        r.ints(body, "ear--public"),
        [1, 1],
        "heard, and waits again"
    );
    let lasting = r.durable(body);

    // Away: Bo stands in as the rig's client, and rings.
    let identity = r.player.identity();
    let bo = r.server.join("bo").expect("bo joins");
    let bo_peer = bo.player_id().expect("accepted");
    std::mem::replace(&mut r.player, bo).leave();
    for _ in 0..400 {
        r.ticks(1);
        if !r.alive(body) {
            break;
        }
    }
    assert!(!r.alive(body), "the body left with her");
    let bo_sender = r.sender(bo_peer);
    r.request(bo_sender, ringer, "ringer", "ring", vec![], false)
        .expect("asked");
    r.ticks(2 * rate);

    let back = r.server.join_as("ada", &identity).expect("ada joins again");
    let ada_peer = back.player_id().expect("accepted");
    std::mem::replace(&mut r.player, back).leave();
    let mut body = None;
    for _ in 0..400 {
        r.ticks(1);
        if let Some(b) = r.by_id(lasting) {
            body = Some(b);
            break;
        }
    }
    let body = body.expect("her body is back");
    r.ticks(2 * rate);
    assert_eq!(
        r.ints(body, "ear--public"),
        [1, 1],
        "the ring while she was away wasn't heard; the call still waits"
    );
    let ada = r.sender(ada_peer);
    r.request(ada, ringer, "ringer", "ring", vec![], false)
        .expect("asked");
    r.ticks(rate);
    assert_eq!(
        r.ints(body, "ear--public"),
        [2, 1],
        "the next ring is heard"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}
