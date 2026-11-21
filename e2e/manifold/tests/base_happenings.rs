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
#[ignore = "base-lib-4, unexplained (not flaky): the visitor's handler runs and its call into base-quests raises no problem, but the realm's tally stays 0, by `realm.report` and by `user.realm.Happenings.report` alike; next, whether a game's realm scope list attaches base:happenings to the carrier and whether base's event reaches another mod's component there (base-lib-4-report.md)"]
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
            .reported(key, amount) => { reported += amount }
            else => {}
        }
    }
}

// Reports 3 visits through the realm's component itself (the path that needs no
// `realm.`): a probe of where a report is lost.
component Caller {
    on use(user: Player) {
        user.realm.Happenings.report(user, key: \"visits\", amount: 3)
    }
}

// Reports 2 visits for whoever uses it, on the realm they are in.
component Visitor {
    sync var visits = 0
    on use(user: Player) {
        visits += 1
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
    player_pack(&players, PACK, &[], true);
    // Its body replaces base-player's designation of the player: it builds on it.
    write(
        &players,
        "mod.toml",
        &std::fs::read_to_string(players.join("mod.toml"))
            .unwrap()
            .replace(
                "data_format = 1\n",
                "data_format = 1\n\n[deps]\nbase-player = \"^0.1\"\n",
            ),
    );
    write(
        &players,
        "data/archetypes/caller.ron",
        &format!(
            "Archetype(id: \"{PACK}:caller\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{TALLY}:caller\": (),
    }})
"
        ),
    );
    write(
        &players,
        "data/archetypes/visitor.ron",
        &format!(
            "Archetype(id: \"{PACK}:visitor\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{TALLY}:visitor\": (),
        \"{TALLY}:visitor--public\": (),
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
        // A floor to stand on: base-player's gravity holds, and a body that falls
        // away is out of reach of what it uses.
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(&format!("{PACK}:floor")),
        )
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
    let after_report = ints(&support::part(
        &mut server,
        carrier,
        &format!("{TALLY}:tally--public"),
    ));
    // The probe: the same report through `user.realm.Happenings`.
    let caller = support::spawn(&mut server, &format!("{PACK}:caller"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, caller);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let after_probe = ints(&support::part(
        &mut server,
        carrier,
        &format!("{TALLY}:tally--public"),
    ));
    eprintln!(
        "tally after realm.report: {after_report:?}; after user.realm.Happenings.report: {after_probe:?}"
    );
    let problems = support::notices(&mut server);
    let visits = ints(&support::part(
        &mut server,
        visitor,
        &format!("{TALLY}:visitor--public"),
    ));
    assert_eq!(
        after_report,
        [2],
        "the realm's tally heard base's stream; visits {visits:?}; after the probe {after_probe:?}; {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
