//! A ray and the body boxes it starts inside (decisions, "Input and prediction"), on
//! the test mod `tests/mods/patina-r7-proofs-4-a` (`scripts/spotter.pta`): the
//! presser's `Spotter` traces the entities along its aim on a press, predicted, and
//! counts what it met with the distance.
//!
//! - `a_ray_doesnt_hit_a_body_box_it_starts_inside`: another player stands where the
//!   presser stands, so the presser's eye is inside their body box. Aimed ahead, the
//!   trace meets nobody, on the presser's machine and on the server alike; with a third
//!   player 5 m ahead it meets the third, at their box's face, on both machines alike,
//!   never the box it started inside.

mod proofs_r7_a_rig;
mod support;

use manifold_mod_test::{Client, Presser, Server};
use proofs_r7_a_rig::{key, rig};

fn step(server: &mut Server, others: &mut [&mut Client], presser: &mut Presser, n: u32) {
    server
        .step_with_pressers(others, &mut [presser], n)
        .unwrap();
}

/// Put player `who`'s body at `at` on the server.
fn put(server: &mut Server, who: u64, at: glam::Vec3) {
    server
        .with_world(move |world| {
            let set = world.resource::<manifold_server_state::connection_set::ConnectionSet>();
            let them = set.player_entity(who).unwrap();
            let mut p = world
                .hecs_ref()
                .get::<&mut manifold_ecs::Tracked<manifold_player::components::Position>>(them)
                .unwrap();
            let tick = p.changed_tick();
            *p.get_mut(tick + 1) = manifold_player::components::Position(at);
        })
        .unwrap();
}

/// The spotter's count and its last distance: a zigzag varint, then an `f64`.
fn spotter_of(bytes: &[u8]) -> (i64, f64) {
    let mut at = 0;
    let n = support::int_at(bytes, &mut at);
    (n, support::f64_at(bytes, &mut at))
}

#[test]
fn a_ray_doesnt_hit_a_body_box_it_starts_inside() {
    let r = rig(&[], &["spotter"], false);
    let proofs_r7_a_rig::Rig {
        mut server,
        mut presser,
        body,
        tmp: _tmp,
        ..
    } = r;
    let spot = key("spot");
    let public = format!("{}--public", key("spotter"));
    let mut inside = server.join("Inside").expect("a second player");
    let mut ahead = server.join("Ahead").expect("a third player");
    step(
        &mut server,
        &mut [&mut inside, &mut ahead],
        &mut presser,
        20,
    );
    let here = support::position(&mut server, body);
    let far = here + manifold_player::forward(0.0, 0.0) * 50.0;
    // The second player where the presser stands; the third well out of the way.
    put(&mut server, inside.player_id().unwrap(), here);
    put(
        &mut server,
        ahead.player_id().unwrap(),
        far + glam::Vec3::new(0.0, 0.0, 0.0),
    );
    presser.look(0.0, 0.0);
    step(
        &mut server,
        &mut [&mut inside, &mut ahead],
        &mut presser,
        10,
    );
    support::watch(&mut server, &mut presser, &mut [&mut inside, &mut ahead]);

    // Aimed ahead from inside the second player's box: nobody is met.
    presser.press(&spot).unwrap();
    assert_eq!(
        spotter_of(&presser.shown(&public).unwrap()).0,
        0,
        "the presser's trace met nobody"
    );
    for _ in 0..300 {
        step(&mut server, &mut [&mut inside, &mut ahead], &mut presser, 1);
        if presser.ledger_len() == 0 {
            break;
        }
    }
    assert!(presser.take_undone().is_empty(), "the server agreed");
    assert_eq!(
        spotter_of(&support::part(&mut server, body, &public)).0,
        0,
        "the server's met nobody either"
    );

    // The third player 5 m ahead: the trace passes out of the box it started in and
    // meets theirs, at its face, on both machines.
    put(
        &mut server,
        ahead.player_id().unwrap(),
        here + manifold_player::forward(0.0, 0.0) * 5.0,
    );
    step(
        &mut server,
        &mut [&mut inside, &mut ahead],
        &mut presser,
        10,
    );
    presser.press(&spot).unwrap();
    let (n, d) = spotter_of(&presser.shown(&public).unwrap());
    assert_eq!(n, 1, "the presser met the third player");
    assert!(
        (4.0..5.0).contains(&d),
        "at their box's face, not at 0: {d}"
    );
    for _ in 0..300 {
        step(&mut server, &mut [&mut inside, &mut ahead], &mut presser, 1);
        if presser.ledger_len() == 0 {
            break;
        }
    }
    assert!(presser.take_undone().is_empty(), "the server agreed");
    let (sn, sd) = spotter_of(&support::part(&mut server, body, &public));
    assert_eq!(sn, 1, "the server met them too");
    assert!(
        (sd - d).abs() < 1e-4,
        "at the same distance on both machines: {d} and {sd}"
    );
    support::quiet(&mut presser);
    assert!(support::notices(&mut server).is_empty());
    server.shutdown().unwrap();
}
