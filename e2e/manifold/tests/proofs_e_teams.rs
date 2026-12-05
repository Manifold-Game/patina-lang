//! Decided rules of teams and players that only a running engine shows
//! (decision-proofs, unit r5/proofs-e2e), on the test mod `tests/mods/patina-proofs-e`
//! (`scripts/teams.pta`, its team kind `patina-proofs-e:crew`):
//!
//! - `a_made_team_is_seen_from_the_next_run_and_keeps_its_offline_members`: the run
//!   that makes a crew sees no one on it; a later run puts ada on it; a run that puts
//!   bob on it and fails undoes the join; ada leaves and is still a member; asked about
//!   after she left, she holds no node, isn't an admin, and a message to her does
//!   nothing and fails nothing.
//! - `a_teams_screen_opens_for_its_members_and_its_close_is_heard_on_the_team`:
//!   `team.open_screen` opens the crew's screen for its member, and its close is heard
//!   by the team's own component.

mod proofs_e_rig;
mod support;

use proofs_e_rig::{join, rig};

/// The muster's synced part: made, members, same_run, admin, may.
fn muster(r: &mut proofs_e_rig::Rig, carrier: u64) -> Vec<i64> {
    r.ints(carrier, "muster--public")
}

#[test]
fn a_made_team_is_seen_from_the_next_run_and_keeps_its_offline_members() {
    let mut r = rig();
    let carrier = r.world_carrier();
    let ada = r.ada();
    r.request(ada, carrier, "muster", "make", vec![], false)
        .unwrap();
    r.ticks(4);
    let m = muster(&mut r, carrier);
    eprintln!("made: {m:?}, {:#?}", r.notices());
    assert_eq!(m[0], 1, "the crew was made: {m:?}");
    assert_eq!(m[2], 10, "the run that made it saw no one on it: {m:?}");
    let crews = r.teams("crew");
    assert_eq!(
        crews.len(),
        1,
        "the engine made it by the next tick: {crews:?}"
    );
    r.request(ada, carrier, "muster", "enlist", vec![], false)
        .unwrap();
    r.ticks(4);
    assert_eq!(muster(&mut r, carrier)[1], 1, "ada joined in a later run");
    // Bob's join in a run that fails is undone.
    let (mut bob, bob_peer, _) = join(&mut r.server, "bob");
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 10)
        .unwrap();
    let bob_sender = r.sender(bob_peer);
    r.request(
        bob_sender,
        carrier,
        "muster",
        "enlist_and_fail",
        vec![],
        false,
    )
    .unwrap();
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 4)
        .unwrap();
    assert_eq!(r.notices().len(), 1, "the run failed: {:#?}", r.notices());
    let crews = r.teams("crew");
    assert_eq!(crews[0].1, vec![ada.1], "bob's join was undone: {crews:?}");
    // Ada is kept, asked about while here, then leaves.
    r.request(ada, carrier, "muster", "keep", vec![], false)
        .unwrap();
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 2)
        .unwrap();
    r.request(ada, carrier, "muster", "ask", vec![], false)
        .unwrap();
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 4)
        .unwrap();
    let here = muster(&mut r, carrier);
    // A development session's player is an admin.
    assert_eq!(here[3..], [1, 1], "here, an admin who may open: {here:?}");
    let proofs_e_rig::Rig {
        mut server,
        player,
        tmp,
        session,
        ..
    } = r;
    player.leave();
    server.step_with(&mut [&mut bob], 20).unwrap();
    assert!(
        support::body_of(&mut server, ada.0).is_none(),
        "ada has left"
    );
    let crews = {
        let kind = format!("{}:crew", proofs_e_rig::MOD);
        server
            .with_world(move |world| {
                world
                    .hecs_ref()
                    .query::<&manifold_engine::teams::Team>()
                    .iter()
                    .filter(|(_, t)| t.kinds.iter().any(|k| *k == kind))
                    .map(|(_, t)| t.members.iter().map(|m| m.player).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            })
            .unwrap()
    };
    assert_eq!(crews, vec![vec![ada.1]], "an offline member stays a member");
    let submit = |server: &mut manifold_mod_test::Server, name: &'static str| {
        let uuid = bob_sender.1;
        server
            .with_world(move |world| {
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    manifold_ecs::Entity::from_bits(carrier).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world,
                    bob_peer,
                    uuid,
                    subject,
                    "patina-proofs-e:muster",
                    name,
                    vec![],
                    false,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap()
            .unwrap();
    };
    submit(&mut server, "count");
    submit(&mut server, "ask");
    server.step_with(&mut [&mut bob], 4).unwrap();
    let away = support::ints(&support::part(
        &mut server,
        carrier,
        "patina-proofs-e:muster--public",
    ));
    eprintln!("away: {away:?}");
    assert_eq!(away[1], 1, "the crew still counts ada: {away:?}");
    assert_eq!(
        away[3..],
        [2, 2],
        "a player who has left holds nothing: {away:?}"
    );
    let notices = support::notices(&mut server);
    assert_eq!(
        notices.len(),
        1,
        "asking about her and telling her failed nothing: {notices:#?}"
    );
    server.shutdown().unwrap();
    drop((tmp, session));
}

#[test]
fn a_teams_screen_opens_for_its_members_and_its_close_is_heard_on_the_team() {
    let mut r = rig();
    let carrier = r.world_carrier();
    let ada = r.ada();
    r.request(ada, carrier, "muster", "make", vec![], false)
        .unwrap();
    r.ticks(4);
    r.request(ada, carrier, "muster", "enlist", vec![], false)
        .unwrap();
    r.ticks(4);
    let crews = r.teams("crew");
    assert_eq!(crews.len(), 1, "{crews:?}");
    let team = crews[0].0;
    r.request(ada, carrier, "muster", "show", vec![], false)
        .unwrap();
    r.ticks(4);
    assert!(r.screen_open(ada.1, "crew"), "the crew's screen is open");
    assert_eq!(r.ints(team, "crew--public"), [0]);
    assert!(r.close_screen(ada.1, "crew"));
    r.ticks(4);
    assert_eq!(
        r.ints(team, "crew--public"),
        [1],
        "the close heard by the team's own component"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}
