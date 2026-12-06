//! A narrower type on a value of the mod's own events [T7; P0503] end to end, in a
//! headless Manifold server: `Health.died` gives `by: Entity`; the watcher's handler
//! written `by: Player` runs when `by` is a player's body (the engine finds the
//! player, `player-of`), and the handler for anything beside it, the less specific,
//! doesn't. One mod, written here: every player's body carries `Health` and
//! `Watcher`, and the watcher hurts its own body once.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, player_pack, write};

const MOD: &str = "patina-eventfilter";
const PACK: &str = "patina-e2e-eventfilter";

const MANIFEST: &str = r#"[package]
id = "patina-eventfilter"
name = "patina-eventfilter"
display_name = "Patina event filters"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_eventfilter.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

/// The script; `crates/patina-db/tests/event_filters.rs` builds the same text.
const SCRIPT: &str = r#"component Health {
    var hurts = 0
    pub event died(by: Entity, at: int)

    pub fn hurt(amount: int, by: Entity) {
        hurts += 1
        emit died(by, at: amount)
    }
}

component Watcher {
    needs health: Health
    sync var runs = 0
    sync var players = 0
    sync var others = 0

    on tick {
        if runs > 0 {
            return
        }
        runs += 1
        health.hurt(3, by: entity)
    }

    on health.died(by: Player, at) {
        players += at
    }

    on health.died(by, at) {
        others += at
    }
}
"#;

const PARTS: &[&str] = &[
    "patina-eventfilter:health",
    "patina-eventfilter:watcher",
    "patina-eventfilter:watcher--public",
];

#[test]
fn a_player_filter_on_a_mods_own_event_takes_a_players_body() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/watcher.pta", SCRIPT);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, PARTS, true);
    let booted = ModTest::at(&dir)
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
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada.player_id().is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let player = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("ada's body");
    server.step_with(&mut [&mut ada], 60).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");

    let got = support::ints(&support::part(
        &mut server,
        body,
        "patina-eventfilter:watcher--public",
    ));
    let [runs, players, others, ..] = got[..] else {
        panic!("three values: {got:?}");
    };
    assert_eq!(runs, 1);
    assert_eq!(players, 3, "the body is a player's: the handler for players ran");
    assert_eq!(others, 0, "the more specific handler took it: the other didn't run");
    server.shutdown().unwrap();
}
