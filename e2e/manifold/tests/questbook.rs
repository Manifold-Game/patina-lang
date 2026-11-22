//! Rung 13, stage 8: the questbook of `examples/scripts/11-questbook` end to end,
//! through the real engine (`specs/rung-13.md`, stage 8). The mod is the example's
//! scripts and chapter in `tests/mods/patina-quests`, on the base library
//! (ladder-on-base 2): base-quests' stream, base-teams' party and base-items' purse,
//! which a `CoinReward` earns base's coins into. A `base` pack gives the seeds and
//! the bread, a `frostcraft` pack the golem, and the players' pack a body carrying
//! the questbook's progress, its stream and the purse, with a pouch and a
//! collector. The rig is `questbook_rig`.

mod questbook_rig;
mod support;

use manifold_ecs::Entity;
use manifold_mod_test::Identity;
use questbook_rig::*;
use support::Session;

/// Collecting (merged in a tick), completing and opening the next with the credit
/// of what is held, kills on the killer's side only, and claims: bread and coins,
/// once.
#[test]
fn a_player_collects_kills_and_claims() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    let mut bo = join(s, "bo");
    move_away(s, &mut bo, 30.0);
    step(s, &mut [&mut ada, &mut bo], 5);
    // Three petals in Ada's bag: Night Gardener's credit when it opens.
    give(s, "ada", "game:night_petal", 3);
    // Ada's book opened when she arrived: what requires nothing, nothing counted.
    let b = book(s, ada.body);
    assert!(b.open.contains_key(FIRST), "{b:?}");
    assert!(b.counts.is_empty(), "{b:?}");

    // Ten seeds in one tick, two stacks: one `happened`, ten counted.
    pick_up(s, &mut ada, "base:wheat_seeds", &[6, 4], 10);
    let b = book(s, ada.body);
    eprintln!("quests: after ten seeds {b:?}");
    assert_eq!(b.counts.get(&format!("{FIRST}/seeds")), Some(&10));

    // Six more: the sixteenth completes the first; the next opens, crediting the
    // petals Ada holds.
    pick_up(s, &mut ada, "base:wheat_seeds", &[6], 16);
    let b = book(s, ada.body);
    eprintln!("quests: after sixteen {b:?}");
    assert!(b.done.contains_key(FIRST), "{b:?}");
    assert!(b.open.contains_key(NEXT), "{b:?}");
    assert_eq!(b.counts.get(&format!("{NEXT}/petals")), Some(&3));

    // A golem Ada kills counts once; one Bo kills doesn't count for Ada.
    kill_golem(s, &mut ada);
    kill_golem(s, &mut bo);
    let b = book(s, ada.body);
    eprintln!("quests: after the golems {b:?}");
    assert_eq!(b.counts.get(&format!("{NEXT}/golem")), Some(&1));
    assert!(book(s, bo.body).counts.is_empty());

    // Five petals more: Night Gardener is done.
    pick_up(s, &mut ada, "game:night_petal", &[5], 8);
    let b = book(s, ada.body);
    assert!(b.done.contains_key(NEXT), "{b:?}");

    // The first claim: four bread, marked; a second gives nothing.
    claim(s, &mut ada, FIRST);
    assert_eq!(held(s, ada.body, "base:bread"), 4);
    let me = format!("{FIRST}/{}", id_text(ada.uuid));
    assert!(book(s, ada.body).claimed.contains_key(&me));
    claim(s, &mut ada, FIRST);
    assert_eq!(held(s, ada.body, "base:bread"), 4);
    // Night Gardener: the lantern and fifty gold in the purse.
    claim(s, &mut ada, NEXT);
    assert_eq!(held(s, ada.body, "game:moon_lantern"), 1);
    assert_eq!(gold(s, ada.body), 50);
    // Bo has done nothing: his claim gives nothing.
    claim(s, &mut bo, FIRST);
    assert_eq!(held(s, bo.body, "base:bread"), 0);
    eprintln!("quests: problems {:?}", support::notices(s));
    r.server.shutdown().unwrap();
    drop(r.tmp);
}

/// Another mod reports to the questbook through `realm.report` (a call between
/// mods): the errand counts it, and completes.
#[test]
fn a_report_from_another_mod_counts() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    step(s, &mut [&mut ada], 5);
    request(s, &ada, "patina-qreport:reporter", "visit", Vec::new());
    step(s, &mut [&mut ada], 5);
    let b = book(s, ada.body);
    eprintln!("quests: after a visit {b:?}");
    assert_eq!(b.counts.get("game:errands/visits/visit"), Some(&2));
    request(s, &ada, "patina-qreport:reporter", "visit", Vec::new());
    step(s, &mut [&mut ada], 5);
    let b = book(s, ada.body);
    assert!(b.done.contains_key("game:errands/visits"), "{b:?}");
    eprintln!("quests: problems {:?}", support::notices(s));
    r.server.shutdown().unwrap();
}

/// A claim the bag can't hold: the bread lands on the ground, the coins in the
/// purse.
#[test]
fn a_claim_the_bag_cant_hold_lands_on_the_ground() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    step(s, &mut [&mut ada], 5);
    pick_up(s, &mut ada, "game:wheat", &[1], 1);
    assert!(book(s, ada.body).done.contains_key("game:errands/chores"));
    // The other three slots full.
    give(s, "ada", "game:night_petal", 64);
    give(s, "ada", "game:night_petal", 64);
    give(s, "ada", "game:night_petal", 64);
    give(s, "ada", "game:wheat", 63);
    // The gives land in the next tick: the bag is full before the claim.
    step(s, &mut [&mut ada], 2);
    assert_eq!(held(s, ada.body, "game:night_petal"), 192);
    assert_eq!(held(s, ada.body, "game:wheat"), 64);
    claim(s, &mut ada, "game:errands/chores");
    step(s, &mut [&mut ada], 5);
    let ground = on_the_ground(s);
    eprintln!(
        "quests: on the ground {ground:?}; bag bread {}",
        held(s, ada.body, "base:bread")
    );
    assert_eq!(held(s, ada.body, "base:bread"), 0);
    assert!(
        ground.contains(&("base:bread".to_string(), 2)),
        "{ground:?}"
    );
    assert_eq!(gold(s, ada.body), 5);
    r.server.shutdown().unwrap();
}

/// A reward that fails (the player's body carries no purse to earn into) undoes the
/// whole claim: no bread, no mark.
#[test]
fn a_failed_reward_undoes_the_whole_claim() {
    let mut r = rig(Setup {
        no_purse: true,
        ..Setup::default()
    });
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    step(s, &mut [&mut ada], 5);
    pick_up(s, &mut ada, "game:wheat", &[1], 1);
    assert!(book(s, ada.body).done.contains_key("game:errands/chores"));
    claim(s, &mut ada, "game:errands/chores");
    let b = book(s, ada.body);
    eprintln!(
        "quests: after a failed claim {b:?}; bread {}; problems {:?}",
        held(s, ada.body, "base:bread"),
        support::notices(s)
    );
    assert_eq!(held(s, ada.body, "base:bread"), 0);
    assert_eq!(gold(s, ada.body), 0);
    assert!(b.claimed.is_empty(), "{b:?}");
    r.server.shutdown().unwrap();
}

/// A party: it starts with its founder's progress, and the progress is the team's;
/// a member's pickup counts for it; who may claim is who was in it when it
/// completed, an offline member too, once back; a player who joined after can't;
/// leaving returns a player's own book, untouched.
#[test]
fn a_partys_progress_is_its_own() {
    let mut r = rig(Setup::default());
    let s = &mut r.server;
    let mut ada = join(s, "ada");
    let bo_id = Identity::seeded(202);
    let bo_client = s.join_as("bo", &bo_id).expect("bo joins");
    let mut bo = arrive(s, bo_client);
    let mut cy = join(s, "cy");
    move_away(s, &mut bo, 30.0);
    move_away(s, &mut cy, 60.0);
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    // Ada's own book, before the party.
    pick_up(s, &mut ada, "base:wheat_seeds", &[2], 2);
    let own = book(s, ada.body);
    assert_eq!(own.counts.get(&format!("{FIRST}/seeds")), Some(&2));

    let team = s
        .make_team("base:party", &[&ada.client, &bo.client])
        .unwrap();
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    let team_entity = s
        .with_world(move |w| {
            manifold_engine::entity_identity::resolve(w, team).map(|e| e.to_bits())
        })
        .unwrap()
        .expect("the team's entity");
    // Ada made it, so it has her progress: her two seeds, not Bo's nothing.
    let party = book(s, team_entity);
    eprintln!("quests: the new party's book {party:?}");
    assert_eq!(party.counts, own.counts, "{party:?}");
    assert!(party.eligible.is_empty(), "{party:?}");
    // Bo's pickup counts for the party: fourteen more complete it.
    pick_up(s, &mut bo, "base:wheat_seeds", &[14], 14);
    let party = book(s, team_entity);
    eprintln!("quests: the party's book {party:?}");
    assert!(party.done.contains_key(FIRST), "{party:?}");
    // Ada's own book is as it was.
    assert_eq!(book(s, ada.body).counts, own.counts);

    // Cy joins after: not his to claim. Bo leaves the server, comes back, claims.
    s.with_world(move |w| {
        let key = w
            .resource::<manifold_server_state::connection_set::ConnectionSet>()
            .get(cy.peer)
            .map(|e| e.persistent_uuid.0)
            .unwrap();
        manifold_engine::teams::join(w, Entity::from_bits(team_entity).unwrap(), key, 0)
            .map_err(|e| format!("{e:?}"))
    })
    .unwrap()
    .unwrap();
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    claim(s, &mut cy, FIRST);
    assert_eq!(held(s, cy.body, "base:bread"), 0);
    let party = book(s, team_entity);
    assert!(
        !party
            .eligible
            .contains_key(&format!("{FIRST}/{}", id_text(cy.uuid))),
        "{party:?}"
    );
    drop(bo);
    step(s, &mut [&mut ada, &mut cy], 20);
    let bo_client = s.join_as("bo", &bo_id).expect("bo comes back");
    let mut bo = arrive(s, bo_client);
    claim(s, &mut bo, FIRST);
    assert_eq!(held(s, bo.body, "base:bread"), 4);
    claim(s, &mut ada, FIRST);
    assert_eq!(held(s, ada.body, "base:bread"), 4);

    // Ada leaves: her own book again, untouched by the party's.
    s.with_world(move |w| {
        let key = w
            .resource::<manifold_server_state::connection_set::ConnectionSet>()
            .get(ada.peer)
            .map(|e| e.persistent_uuid.0)
            .unwrap();
        Ok::<bool, String>(manifold_engine::teams::leave(
            w,
            Entity::from_bits(team_entity).unwrap(),
            key,
            0,
        ))
    })
    .unwrap()
    .unwrap();
    step(s, &mut [&mut ada, &mut bo, &mut cy], 5);
    let party = book(s, team_entity);
    assert_eq!(
        book(s, ada.body).counts,
        own.counts,
        "her own book, as she left it"
    );
    // Her pickup counts there now, and the party's book doesn't move.
    pick_up(s, &mut ada, "base:wheat_seeds", &[1], 3);
    let b = book(s, ada.body);
    eprintln!("quests: Ada's own book after leaving {b:?}");
    assert_eq!(b.counts.get(&format!("{FIRST}/seeds")), Some(&3), "{b:?}");
    assert_eq!(book(s, team_entity).counts, party.counts);
    assert_eq!(book(s, team_entity).done, party.done);
    eprintln!("quests: problems {:?}", support::notices(s));
    r.server.shutdown().unwrap();
}

/// A restart keeps every count; a data edit that lowers a goal completes what is
/// already past it (1.14).
#[test]
fn a_restart_keeps_the_counts_and_a_lowered_goal_completes() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = write_all(tmp.path(), Setup::default());
    build_all(&dirs);
    let saves = tmp.path().join("saves");
    let ada_id = Identity::seeded(201);
    let mut s = serve(&dirs, &saves);
    let client = s.join_as("ada", &ada_id).expect("joins");
    let mut ada = arrive(&mut s, client);
    step(&mut s, &mut [&mut ada], 5);
    pick_up(&mut s, &mut ada, "base:wheat_seeds", &[10], 10);
    let before = book(&mut s, ada.body);
    assert_eq!(before.counts.get(&format!("{FIRST}/seeds")), Some(&10));
    drop(ada);
    s.shutdown().unwrap();

    // The same world again: every count kept.
    let mut s = serve(&dirs, &saves);
    let client = s.join_as("ada", &ada_id).expect("joins again");
    let mut ada = arrive(&mut s, client);
    step(&mut s, &mut [&mut ada], 5);
    let after = book(&mut s, ada.body);
    eprintln!("quests: after the restart {after:?}");
    assert_eq!(after.counts, before.counts, "every count kept");
    drop(ada);
    s.shutdown().unwrap();

    // Again, the chapter's first goal lowered to eight.
    write_quests(
        &dirs.quests,
        Setup {
            first_goal: Some(8),
            ..Setup::default()
        },
    );
    Session::open(
        &dirs.quests,
        &[
            dirs.gold.clone(),
            dirs.base.clone(),
            dirs.frost.clone(),
            dirs.pack.clone(),
        ],
    )
    .build()
    .unwrap_or_else(|e| panic!("the questbook compiles again: {e:#?}"));
    let mut s = serve(&dirs, &saves);
    let client = s.join_as("ada", &ada_id).expect("joins a third time");
    let mut ada = arrive(&mut s, client);
    step(&mut s, &mut [&mut ada], 5);
    // Her arrival follows the edit: ten is past eight.
    let b = book(&mut s, ada.body);
    eprintln!("quests: after the edit {b:?}");
    assert!(b.done.contains_key(FIRST), "{b:?}");
    eprintln!("quests: problems {:?}", support::notices(&mut s));
    s.shutdown().unwrap();
    let _ = QUESTS;
}
