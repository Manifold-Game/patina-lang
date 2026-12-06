//! A motion's step and its player's keys (decisions, "Input and prediction": P4,
//! revised), on the test mod `tests/mods/patina-r7-proofs-4-a` (`scripts/feel.pta`):
//! `Feel` pushes its body east when its step sees any movement key, north when it
//! sees none. A use of the wheel starts it on the user for a second; a use of the
//! runner, a creature's body (the engine's agent: a walker with no player), starts it
//! on the runner itself.
//!
//! - `a_body_with_no_player_or_a_downed_one_has_no_keys`: a player holding forward
//!   goes east (their keys reach the step); the same player down (carrying the
//!   engine's `Corpse`), holding the same keys, goes north; the runner, which no player
//!   controls, goes north.

mod proofs_r7_a_rig;
mod support;

use proofs_r7_a_rig::{MOD, PACK, rig_built};

fn pack() -> Vec<(String, String)> {
    vec![
        (
            "data/archetypes/wheel.ron".into(),
            format!(
                "Archetype(id: \"{PACK}:wheel\", persistence: Session,
    components: {{
        \"manifold-sim:position\": (),
        \"{MOD}:wheel\": (),
    }})
"
            ),
        ),
        (
            "data/archetypes/runner.ron".into(),
            format!(
                "Archetype(id: \"{PACK}:runner\", persistence: Session,
    spatial_layers: [\"{PACK}:creature\"],
    components: {{
        \"manifold-sim:position\": (), \"manifold-sim:velocity\": (), \"manifold-sim:yaw\": (),
        \"manifold-sim:pitch\": (), \"manifold-sim:motion-mode\": (),
        \"manifold-nav:locomotion\": (profile: \"{PACK}:walker\"),
        \"{MOD}:runner\": (),
    }})
"
            ),
        ),
        (
            "data/locomotion/walker.ron".into(),
            format!(
                "LocomotionProfile(
    id: \"{PACK}:walker\",
    class: \"{PACK}:walker_small\",
    body: (width: 0.6, height: 0.7),
    speed: (walk: 3.0, sprint: 6.0, swim: 1.2, climb: 0.0),
    step: 0.5,
    jump: 1.1,
    max_drop: 3,
    gap_jump: Auto,
    turn_rate_deg_per_s: 540.0,
    arrive_radius: 1.0,
    strafe: false,
    can_swim: true,
    malus: {{
        Water: 8,
        WaterShallow: 2,
        HazardFluid: Impassable,
        DoorClosed: Impassable,
    }},
    drop_malus: (free_blocks: 3, per_block: 12),
    search: (follow_range: 32),
    avoidance: Separation,
    knockback: (lock_ticks: 8, carry_decay_ground: 12.0, carry_decay_air: 0.5, carry_max: 80.0),
    mass_kg: 80.0,
    impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    terminal_velocity: 30.0,
    stride: 1.8,
)
"
            ),
        ),
        (
            "data/nav_classes/walker.ron".into(),
            format!(
                "NavClass(
    id: \"{PACK}:walker_small\",
    width: 0.98,
    height: 0.98,
    medium: Walk(step: 0.5, jump: 1.0, max_drop: 3, gap: 1, can_swim: true, can_climb: true),
)
"
            ),
        ),
        (
            "data/spatial-layers/creature.ron".into(),
            format!("SpatialLayer(id: \"{PACK}:creature\")\n"),
        ),
    ]
}

/// Where `entity` went in the second after `start`: east and north, metres.
fn went(server: &mut manifold_mod_test::Server, entity: u64, from: glam::Vec3) -> (f32, f32) {
    let to = support::position(server, entity);
    (to.x - from.x, from.z - to.z)
}

#[test]
fn a_body_with_no_player_or_a_downed_one_has_no_keys() {
    let pack = pack();
    let pack: Vec<(&str, &str)> = pack.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let mut r = rig_built(&[], &[], false, &pack, |dir, deps| {
        support::Session::open(dir, deps)
    });
    let rate = support::tick_rate(&mut r.server);
    r.presser.look(0.0, 0.0);
    r.step(rate);
    let start = support::position(&mut r.server, r.body);
    // The wheel and the runner behind her, out of her way.
    let wheel = support::spawn(
        &mut r.server,
        &format!("{PACK}:wheel"),
        start + glam::Vec3::new(0.0, 0.0, 20.0),
    );
    let runner = support::spawn(
        &mut r.server,
        &format!("{PACK}:runner"),
        start + glam::Vec3::new(-6.0, 0.0, 6.0),
    );
    r.step(10);

    // Holding forward, her keys reach the step: east.
    r.presser.steer(0.0, 1.0, 0.0);
    r.step(2);
    let from = support::position(&mut r.server, r.body);
    support::use_entity(&mut r.server, r.body, wheel);
    r.step(rate);
    let (east, north) = went(&mut r.server, r.body, from);
    assert!(
        east > 2.0 && north.abs() < 0.5,
        "her keys reached the step: {east} m east, {north} m north"
    );
    r.presser.steer(0.0, 0.0, 0.0);
    r.step(rate);

    // Down, holding the same keys: none reach the step, so north.
    let body = r.body;
    r.server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(body).unwrap();
            world
                .insert_bundle(
                    e,
                    (manifold_ecs::Tracked::new(
                        manifold_gameplay::death::Corpse {
                            died_tick: 0,
                            despawn_at: u64::MAX,
                            mode: manifold_gameplay::death::CorpseModeWire::None,
                        },
                    ),),
                )
                .expect("she is down");
        })
        .unwrap();
    r.presser.steer(0.0, 1.0, 0.0);
    r.step(2);
    let from = support::position(&mut r.server, r.body);
    support::use_entity(&mut r.server, r.body, wheel);
    r.step(rate);
    let (east, north) = went(&mut r.server, r.body, from);
    assert!(
        north > 2.0 && east.abs() < 0.5,
        "a downed body has no keys: {east} m east, {north} m north"
    );
    r.presser.steer(0.0, 0.0, 0.0);

    // The runner, which no player controls: north, whatever she holds.
    r.presser.steer(0.0, 1.0, 0.0);
    let from = support::position(&mut r.server, runner);
    support::use_entity(&mut r.server, r.body, runner);
    r.step(rate);
    let (east, north) = went(&mut r.server, runner, from);
    assert!(
        north > 2.0 && east.abs() < 0.5,
        "a body with no player has no keys: {east} m east, {north} m north"
    );
    let problems = r.notices();
    assert!(problems.is_empty(), "{problems:#?}");
    r.server.shutdown().unwrap();
}
