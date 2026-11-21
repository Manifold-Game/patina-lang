//! base-teams' `Sides` in Patina (base-lib-4), loaded as the pack, used by a game's
//! mod through `needs sides: Sides`: `sides.make(in_realm_of: user)` makes the match's
//! two sides in the user's realm (`world.create_team`, the engine's E14; they exist
//! from the next tick), and `sides.join(user)` puts the user on the side with fewer
//! players through that side's own `Side` (the owner's decision: a team's members have
//! one owner, its kind's component). Base packs manage teams (the engine's E15).
//!
//! ada uses the game's match: the first use makes the sides (no side yet). A team made
//! from code doesn't carry its kind's component yet (the engine's E18, base-lib-4's
//! asks): the second use finds no `Side` on either side, so the join waits. The test
//! then gives each side its `Side`, as E18 will, and the third use puts her on one,
//! through the side's own `enlist`: then she is on a `base:side` team.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const MATCH: &str = "patina-e2e-sides";
const PACK: &str = "patina-e2e-sides-things";

#[test]
fn a_game_puts_a_player_on_a_base_side() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(MATCH);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{MATCH}\"
name = \"{MATCH}\"
display_name = \"{MATCH}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"match.component.wasm\"
data_format = 1

[deps]
base-teams = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "scripts/match.pta",
        "// Makes the sides, then puts whoever uses it on one.
component Match {
    needs sides: Sides
    sync var uses = 0
    sync var placed = 0
    on use(user: Player) {
        uses += 1
        sides.make(in_realm_of: user)
        if sides.join(user) { placed += 1 }
    }
}
",
    );
    let base = base_packs(&["base-teams"]);
    Session::open(&game, &base)
        .build()
        .expect("the match builds against base-teams");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/match.ron",
        &format!(
            "Archetype(id: \"{PACK}:match\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"base:sides\": (),
        \"{MATCH}:match\": (),
        \"{MATCH}:match--public\": (),
    }})
"
        ),
    );
    // A `Side`'s first state, from an entity spawned with one: what E18 will give a
    // side made from code.
    write(
        &players,
        "data/archetypes/side_state.ron",
        &format!(
            "Archetype(id: \"{PACK}:side_state\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"base:side\": (),
    }})
"
        ),
    );
    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the match and base-teams boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let player = ada.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        body = support::body_of(&mut server, player);
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let game_match = support::spawn(&mut server, &format!("{PACK}:match"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let public = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            game_match,
            &format!("{MATCH}:match--public"),
        ))
    };
    support::use_entity(&mut server, body, game_match);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        public(&mut server),
        [1, 0],
        "the sides made, no one on them yet"
    );
    let made = sides(&mut server);
    assert_eq!(made.len(), 2, "two sides made: {made:?}");
    assert!(
        made.iter().all(|(_, members)| *members == 0),
        "no one on them: {made:?}"
    );
    // E18's wait: neither side carries its `Side`, so the join goes nowhere. When the
    // engine gives a made team its kind's component, this use puts her on a side.
    support::use_entity(&mut server, body, game_match);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        public(&mut server),
        [2, 0],
        "the join waits on the engine's E18 (a team made from code carries its kind's \
         component); when it lands, she is on a side here: update this test"
    );
    // E18 stood in: each side gets a `Side`'s first state.
    let state = support::spawn(&mut server, &format!("{PACK}:side_state"), at);
    let side = support::part(&mut server, state, "base:side");
    let type_id = patina_manifold::decls::type_id("base:side");
    server
        .with_world(move |world| {
            let tick = manifold_server_state::teams::current_tick(world);
            for (team, _) in sides_in(world) {
                let mut bag = manifold_engine::DynComponents::new();
                bag.set(type_id, side.clone(), tick);
                world
                    .insert_component(manifold_ecs::Entity::from_bits(team).unwrap(), bag)
                    .unwrap();
            }
        })
        .unwrap();
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, game_match);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let problems = support::notices(&mut server);
    assert_eq!(public(&mut server), [3, 1], "on a side: {problems:#?}");
    let made = sides(&mut server);
    assert_eq!(
        made.iter().map(|(_, members)| members).sum::<usize>(),
        1,
        "ada on one side: {made:?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// The world's `base:side` teams: each one's entity and member count.
fn sides(server: &mut manifold_mod_test::Server) -> Vec<(u64, usize)> {
    server.with_world(|world| sides_in(world)).unwrap()
}

fn sides_in(world: &manifold_ecs::VoxelWorld) -> Vec<(u64, usize)> {
    world
        .hecs_ref()
        .query::<&manifold_engine::teams::Team>()
        .iter()
        .filter(|(_, team)| team.kinds.iter().any(|k| k == "base:side"))
        .map(|(e, team)| (manifold_ecs::Entity(e).to_bits(), team.members.len()))
        .collect()
}
