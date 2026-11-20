//! The base library's first code (base-lib-1, step 5): base-items' currency, `Coins`
//! and `CoinPurse`, written in Patina in the base pack itself and loaded as the pack
//! (its committed component, built from `base-items/scripts/coins.pta`), and a mod of
//! a game that pays into it. The purse is keyed `base:coin_purse` and its functions
//! `base-items::CoinPurse.<fn>` (K1), so the engine must key a code module's
//! components in the namespace it declares (engine ask E7): until the slice has E7
//! this test is ignored, and fails on the purse's key when run.
//!
//! A player's body carries the purse (Studio › Experience › Player components); a
//! placed thing of the game's mod pays whoever uses it 3 coins with `earn`, minted in
//! the base pack's name; the balance is the coins' mirror in the purse's owner part.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, player_pack, write};

const PAYER: &str = "patina-e2e-payer";
const PACK: &str = "patina-e2e-purse-holders";
const OWNER_PART: &str = "base:coin_purse--owner";

#[test]
#[ignore = "needs the engine's E7 (a code module's components keyed in its namespace): \
            run with --ignored once the slice has it"]
fn a_game_pays_into_the_base_librarys_purse() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let payer = tmp.path().join(PAYER);
    write(
        &payer,
        "mod.toml",
        &format!(
            "[package]
id = \"{PAYER}\"
name = \"{PAYER}\"
display_name = \"{PAYER}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"payer.component.wasm\"
data_format = 1

[deps]
base-items = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &payer,
        "scripts/payer.pta",
        "// Pays whoever uses it, into the base library's purse.
component Payer {
    on use(user: Player) {
        if let p: Player with CoinPurse = user {
            p.CoinPurse.earn(3, from: \"a test's payer\")
        }
    }
}
",
    );
    let base = base_packs(&["base-items"]);
    let mut session = Session::open(&payer, &base);
    session
        .build()
        .expect("the payer builds against base-items");

    let players = tmp.path().join(PACK);
    player_pack(
        &players,
        PACK,
        &["base:coin_purse", "base:coin_purse--owner"],
        false,
    );
    write(
        &players,
        "data/archetypes/payer.ron",
        &format!(
            "Archetype(id: \"{PACK}:payer\", persistence: External,
    components: {{ \"manifold-sim:position\": (), \"{PAYER}:payer\": () }})
"
        ),
    );
    let mut test = ModTest::at(&payer);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the payer and the base packs boot");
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
    let thing = support::spawn(&mut server, &format!("{PACK}:payer"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let balance = |server: &mut manifold_mod_test::Server| {
        support::varint(&support::part(server, body, OWNER_PART), &mut 0)
    };
    assert_eq!(balance(&mut server), 0);
    support::use_entity(&mut server, body, thing);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(balance(&mut server), 3, "paid through base-items' purse");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
