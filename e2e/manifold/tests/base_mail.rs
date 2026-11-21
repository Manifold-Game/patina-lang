//! base-items' `Mail` and `CoinPurse.withdraw` in Patina (base-lib-3), loaded as the
//! pack, used by a game's mod: `world.Mail` is a dependency's world component (the game
//! names `base:mail` among its world components), and `withdraw`, which can fail, is
//! called from another mod (K2h). Their keys are `base:` (K1).
//!
//! A use of the game's till earns the user 5 coins, withdraws 2 and mails them back
//! (they carry a purse and are here, so the mail deposits them at once): 5 in the purse,
//! and the till paid once. A second use with the coins earned again: 10.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, base_packs, home, ints, player_pack, write};

const SHOP: &str = "patina-e2e-shop";
const PACK: &str = "patina-e2e-shop-things";
const OWNER_PART: &str = "base:coin_purse--owner";

#[test]
fn a_game_withdraws_and_mails_coins_through_base_items() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(SHOP);
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{SHOP}\"
name = \"{SHOP}\"
display_name = \"{SHOP}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"shop.component.wasm\"
data_format = 1

[deps]
base-items = \"^0.1\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        &game,
        "data/scope_components/world.ron",
        &format!(
            "// The game's world components: the base library's mail.
ScopeComponents(id: \"{SHOP}:world\", scope: World, components: [\"base:mail\"])
"
        ),
    );
    write(
        &game,
        "scripts/till.pta",
        "// Earns the user 5 coins, takes 2 back and mails them to them.
component Till {
    sync var paid = 0
    on use(user: Player) {
        if let p: Player with CoinPurse = user {
            p.CoinPurse.earn(5, from: \"the till\")
            let coins = p.CoinPurse.withdraw(2) ?? return
            world.Mail.send_coins(coins, to: user)
            paid += 1
        }
    }
}
",
    );
    let base = base_packs(&["base-items"]);
    Session::open(&game, &base)
        .build()
        .expect("the till builds against base-items");
    let players = tmp.path().join(PACK);
    player_pack(
        &players,
        PACK,
        &["base:coin_purse", "base:coin_purse--owner"],
        false,
    );
    write(
        &players,
        "data/archetypes/till.ron",
        &format!(
            "Archetype(id: \"{PACK}:till\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{SHOP}:till\": (),
        \"{SHOP}:till--public\": (),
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
        .expect("the till and base-items boot");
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
    let till = support::spawn(&mut server, &format!("{PACK}:till"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let balance = |server: &mut manifold_mod_test::Server| {
        support::varint(&support::part(server, body, OWNER_PART), &mut 0)
    };
    let paid = |server: &mut manifold_mod_test::Server| {
        ints(&support::part(
            server,
            till,
            &format!("{SHOP}:till--public"),
        ))
    };
    support::use_entity(&mut server, body, till);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(paid(&mut server), [1], "withdrawn and mailed");
    assert_eq!(balance(&mut server), 5, "5 earned, 2 out and back");
    support::use_entity(&mut server, body, till);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(balance(&mut server), 10);
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
