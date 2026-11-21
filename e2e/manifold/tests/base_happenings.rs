//! base-quests' happenings stream in Patina (base-lib-4), loaded as the pack, used by
//! a game's mod: the game's realm component hears base's `realm.happened` (a
//! dependency's realm event, K7), and the game reports with `realm.report(player,
//! key:, amount:)`, a call of base's `Happenings.report` on the realm the player is in
//! (K7). Its key is `base:happenings` (K1).
//!
//! A use of the game's visitor reports 2 visits for the user: the realm's tally hears
//! `.reported("visits", 2)`.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const TALLY: &str = "patina-e2e-tally";
const PACK: &str = "patina-e2e-tally-things";

/// The default realm's carrier.
fn realm_carrier(server: &mut manifold_mod_test::Server) -> u64 {
    server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<&manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>>()
                .iter()
                .find(|(_, c)| {
                    c.get().0
                        == manifold_engine::scope_carrier::Scope::Realm("manifold:default".into())
                })
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default realm has a carrier")
}

#[test]
fn a_game_hears_and_reports_to_base_happenings() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(TALLY);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{TALLY}\"
name = \"{TALLY}\"
display_name = \"{TALLY}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"tally.component.wasm\"
data_format = 1

[deps]
base-quests = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "data/scope_components/realm.ron",
        &format!(
            "// On the default realm's carrier: base's stream, and the game's tally of it.
ScopeComponents(id: \"{TALLY}:realm\", scope: Realm(\"manifold:default\"),
    components: [\"base:happenings\", \"{TALLY}:tally\"])
"
        ),
    );
    write(
        &game,
        "scripts/tally.pta",
        "// On the realm's carrier: counts what base's stream says was reported.
component Tally {
    sync var reported = 0
    on realm.happened(player: Player, what: Happened) {
        match what {
            .reported(key, amount) => reported += amount
            else => {}
        }
    }
}

// Reports 2 visits for whoever uses it, on the realm they are in.
component Visitor {
    on use(user: Player) {
        realm.report(user, key: \"visits\", amount: 2)
    }
}
",
    );
    let base = base_packs(&["base-quests"]);
    Session::open(&game, &base)
        .build()
        .expect("the tally builds against base-quests");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/visitor.ron",
        &format!(
            "Archetype(id: \"{PACK}:visitor\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{TALLY}:visitor\": (),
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
        .expect("the tally and base-quests boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let visitor = support::spawn(&mut server, &format!("{PACK}:visitor"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, visitor);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let carrier = realm_carrier(&mut server);
    assert_eq!(
        ints(&support::part(&mut server, carrier, &format!("{TALLY}:tally--public"))),
        [2],
        "the realm's tally heard base's stream"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
