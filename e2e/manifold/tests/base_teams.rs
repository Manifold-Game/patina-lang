//! base-teams' `Scoreboard` in Patina (base-lib-2), loaded as the pack (its committed
//! component), used by a game's mod through `needs` (K2a): a `Team` passed to its
//! `award`, a team's points read back with `of`, and `leader()`'s `Team?` (K2g's teams
//! and optionals across a call between mods). Its key is `base:scoreboard` (K1), which
//! the engine keys in the pack's namespace since E7.
//!
//! The game declares a team kind, `red`; the test makes a red team with ada on it. Each
//! use of the flag awards the user's side 3 points, then reads them back and asks who
//! leads: 3, then 6, red leading both times.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const MATCH: &str = "patina-e2e-match";
const PACK: &str = "patina-e2e-match-things";

#[test]
fn a_game_scores_its_teams_on_base_teams_scoreboard() {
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
        "data/team_kinds/red.ron",
        &format!("(id: \"{MATCH}:red\", allied: true)\n"),
    );
    write(
        &game,
        "scripts/match.pta",
        &format!(
            "// The match's flag: a use awards the user's side 3 points on the base library's
// Scoreboard, then reads its points back and asks who leads.
component Flag {{
    needs score: Scoreboard
    sync var awards = 0
    sync var points = 0
    sync var leads = 0
    on use(user: Player) {{
        if let side = user.team(@{MATCH}:red) {{
            score.award(3, to: side)
            awards += 1
            points = score.of(side)
            if let first = score.leader() {{
                if first == side {{ leads += 1 }}
            }}
        }}
    }}
}}
"
        ),
    );
    let base = base_packs(&["base-teams"]);
    let mut session = Session::open(&game, &base);
    session
        .build()
        .expect("the match builds against base-teams");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/flag.ron",
        &format!(
            "Archetype(id: \"{PACK}:flag\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"base:scoreboard\": (),
        \"base:scoreboard--public\": (),
        \"{MATCH}:flag\": (),
        \"{MATCH}:flag--public\": (),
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
        .expect("the match and the base packs boot");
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
    let uuid = server
        .with_world(move |world| {
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_id == player)
                .map(|e| e.persistent_uuid.0)
        })
        .unwrap()
        .expect("connected");
    // A red team, with ada on it.
    let red = format!("{MATCH}:red");
    let made = server
        .with_world(move |world| {
            let team = manifold_engine::teams::create(
                world,
                &[red.as_str()],
                manifold_engine::teams::TeamScope::Experience,
            )
            .map_err(|e| format!("{e:?}"))?;
            manifold_engine::teams::join(world, team, uuid, 0).map_err(|e| format!("{e:?}"))?;
            Ok::<_, String>(team.to_bits())
        })
        .unwrap();
    made.expect("a red team with ada");
    let at = support::position(&mut server, body);
    let flag = support::spawn(&mut server, &format!("{PACK}:flag"), at);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let public = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            flag,
            &format!("{MATCH}:flag--public"),
        ))
    };

    support::use_entity(&mut server, body, flag);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(public(&mut server), [1, 3, 1], "3 points, red leads");
    support::use_entity(&mut server, body, flag);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(public(&mut server), [2, 6, 2], "6 points, red still leads");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// base-teams' team kinds (base-lib-3): `base:party`, `base:guild` and `base:side`,
/// each keyed like its component (`Party`, `Guild`, `Side` in base-teams' scripts), so a
/// game names the component where a `TeamKind` is wanted and gets the base kind
/// (`user.team(Party)`). The test puts ada in a party; a use counts the user's party,
/// and no side.
#[test]
fn a_game_finds_its_players_base_party() {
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
        "scripts/roster.pta",
        "// Who the user plays with: their party, and their side.
component Roster {
    sync var in_party = 0
    sync var on_side = 0
    on use(user: Player) {
        if let p = user.team(Party) { in_party += 1 }
        if let s = user.team(Side) { on_side += 1 }
    }
}
",
    );
    let base = base_packs(&["base-teams"]);
    Session::open(&game, &base)
        .build()
        .expect("the roster builds against base-teams");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/roster.ron",
        &format!(
            "Archetype(id: \"{PACK}:roster\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{MATCH}:roster\": (),
        \"{MATCH}:roster--public\": (),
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
        .expect("the roster and base-teams boot");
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
    let uuid = server
        .with_world(move |world| {
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_id == player)
                .map(|e| e.persistent_uuid.0)
        })
        .unwrap()
        .expect("connected");
    // A party (base's kind), with ada in it.
    let made = server
        .with_world(move |world| {
            let team = manifold_engine::teams::create(
                world,
                &["base:party"],
                manifold_engine::teams::TeamScope::Experience,
            )
            .map_err(|e| format!("{e:?}"))?;
            manifold_engine::teams::join(world, team, uuid, 0).map_err(|e| format!("{e:?}"))?;
            Ok::<_, String>(team.to_bits())
        })
        .unwrap();
    made.expect("a base party with ada");
    let at = support::position(&mut server, body);
    let roster = support::spawn(&mut server, &format!("{PACK}:roster"), at);
    server.step_with(&mut [&mut ada], 4).unwrap();
    support::use_entity(&mut server, body, roster);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        ints(&support::part(
            &mut server,
            roster,
            &format!("{MATCH}:roster--public")
        )),
        [1, 0],
        "ada's party found by base's kind; she is on no side"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
