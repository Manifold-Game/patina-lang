//! Rung 13, stage 5: a call between mods by component (X4) through the real
//! engine, with a dependency's amount minted by its owner's grant (E7). The
//! currency's mod grants the minter; the minter's realm component, asked by a
//! player, mints the currency and hands it to the purse on the player's body, a
//! function of the currency's mod that runs as that mod. The purse holds it, and
//! the economy report names the minter as the source.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const GOLD: &str = "patina-qgold";
const MINTER: &str = "patina-qx";
const PACK: &str = "patina-e2e-qx";

const GOLD_MANIFEST: &str = r#"[package]
id = "patina-qgold"
name = "patina-qgold"
display_name = "Patina quest gold"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qgold.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

/// The currency: an amount, and the purse every player's body carries. Other mods
/// deposit into it through its `pub fn`, which runs as this mod (X4). The test's
/// own (it was the questbook's stand-in for a currency before the base library had
/// one, ladder-on-base 2).
const GOLD_SCRIPT: &str = r#"// The currency: the amount, and the purse a player's body carries.

pub amount Gold                       // conserved: only mint makes it, only burn ends it

pub component CoinPurse {
    sync(owner) var balance: Gold = Gold.zero   // only this player's client sees it

    pub fn deposit(coins: Gold) {
        balance.merge(coins)
    }
}
"#;

const GOLD_GRANTS: &str = "[\n    (kind: \"patina-qgold:gold\", minters: [\"patina-qx\"]),\n]\n";

const MINTER_MANIFEST: &str = r#"[package]
id = "patina-qx"
name = "patina-qx"
display_name = "Patina quest minter"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_qx.component.wasm"
data_format = 1

[deps]
patina-qgold = "*"

[permissions]
uses = ["item.mint-granted"]

[runtime]
memory = "scratch"
"#;

const MINTER_SCRIPT: &str = r#"// On the realm's carrier: pays whoever asks from its own mint of the currency,
// into the purse the currency's mod keeps on their body.
component Payer {
    var paid = 0

    on request pay(player: Player with CoinPurse) {
        player.CoinPurse.deposit(Gold.mint(3, reason: "quest reward"))
        paid += 1
    }
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-qx:realm",
    scope: Realm("manifold:default"),
    components: ["patina-qx:payer"],
)
"#;

fn join(server: &mut Server, name: &str) -> (Client, u64, [u8; 16], u64) {
    let mut client = server.join(name).expect("joins");
    let player = client.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        server.step_with(&mut [&mut client], 1).unwrap();
        body = support::body_of(server, player);
        if body.is_some() {
            break;
        }
    }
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
    (client, player, uuid, body.expect("a body"))
}

fn realm_carrier(server: &mut Server) -> u64 {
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
                .map(|(e, _)| Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default realm has a carrier")
}

#[test]
fn a_dependents_mint_reaches_the_owners_purse() {
    let tmp = tempfile::tempdir().unwrap();
    let gold = tmp.path().join(GOLD);
    write(&gold, "mod.toml", GOLD_MANIFEST);
    write(&gold, "scripts/gold.pta", GOLD_SCRIPT);
    write(&gold, "data/declarations/mint_grants.ron", GOLD_GRANTS);
    Session::open(&gold, &[])
        .build()
        .unwrap_or_else(|e| panic!("the currency compiles: {e:#?}"));
    let minter = tmp.path().join(MINTER);
    write(&minter, "mod.toml", MINTER_MANIFEST);
    write(&minter, "scripts/payer.pta", MINTER_SCRIPT);
    write(&minter, "data/scope_components/realm.ron", REALM_COMPONENTS);
    Session::open(&minter, std::slice::from_ref(&gold))
        .build()
        .unwrap_or_else(|e| panic!("the minter compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(
        &pack,
        PACK,
        &["patina-qgold:coin_purse", "patina-qgold:coin_purse--owner"],
        true,
    );
    let booted = ModTest::at(&minter)
        .with_dev_mod(&gold)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let (mut ada, peer, uuid, body) = join(&mut server, "ada");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let carrier = realm_carrier(&mut server);
    let submitted = server
        .with_world(move |world| {
            let subject = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(carrier).unwrap(),
            );
            manifold_server_state::script_host::requests::submit(
                world,
                peer,
                uuid,
                subject,
                "patina-qx:payer",
                "pay",
                Vec::new(),
                false,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    eprintln!("x4: the request: {submitted:?}");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let purse = support::part_or_none(&mut server, body, "patina-qgold:coin_purse--owner");
    let balance = purse.as_ref().map(|b| support::varint(b, &mut 0));
    let paid = support::part_or_none(&mut server, carrier, "patina-qx:payer")
        .map(|b| support::int_at(&b, &mut 0));
    let granted = server
        .with_world(|world| {
            let entries: Vec<_> = world
                .resource::<manifold_server_state::items::ItemLedger>()
                .buffer
                .pending()
                .to_vec();
            let report = manifold_item::economy::report(&entries, None);
            report
                .section(&manifold_item::economy::Subject::Amount(
                    "patina-qgold:gold".into(),
                ))
                .map(|s| {
                    s.granted()
                        .into_iter()
                        .map(|(m, r, n)| (m.to_string(), r.to_string(), n))
                        .collect::<Vec<_>>()
                })
        })
        .unwrap();
    eprintln!("x4: the purse {balance:?}, paid {paid:?}, granted {granted:?}");
    eprintln!("x4: problems: {:?}", support::notices(&mut server));
    server.shutdown().unwrap();
    assert_eq!(paid, Some(1));
    assert_eq!(balance, Some(3));
    assert_eq!(
        granted,
        Some(vec![(
            "patina-qx".to_string(),
            "quest reward".to_string(),
            3
        )])
    );
}
