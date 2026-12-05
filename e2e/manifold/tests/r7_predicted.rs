//! `random` in predicted code (P7; unit r7/predicted), on the test mod
//! `tests/mods/patina-r7-predicted`: its component on the body of a predicting client
//! (`manifold-mod-test`'s `Presser`, its server's answers held back six ticks), as
//! `proofs_f_predicted.rs` puts them.
//!
//! - `random_in_predicted_code_is_drawn_alike_on_both_machines`: a press draws in the
//!   handler, in a function it calls and after a `server { }` block that draws too;
//!   the presser shows its draws at once, the server draws the same, and nothing is
//!   undone or diverges. A second press draws afresh.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, int_at, player_pack};

const MOD_ID: &str = "patina-r7-predicted";
const PACK: &str = "patina-e2e-r7-predicted";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;
const DICE: &str = "patina-r7-predicted:dice--public";

/// `Dice`'s synced part: `rolls`, `a`, `b`, `c` and `spread`.
fn dice(bytes: &[u8]) -> (Vec<i64>, f64) {
    let mut at = 0;
    let ints = (0..4).map(|_| int_at(bytes, &mut at)).collect();
    let spread = f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    (ints, spread)
}

#[test]
fn random_in_predicted_code_is_drawn_alike_on_both_machines() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    Session::open(&dir, &[])
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let players = tmp.path().join(PACK);
    player_pack(
        &players,
        PACK,
        &[
            "patina-r7-predicted:dice",
            "patina-r7-predicted:dice--public",
        ],
        true,
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server: Server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut presser: Presser = server
        .join_presser(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let me = support::body_of(&mut server, presser.player_id().unwrap()).expect("its body");
    support::watch(&mut server, &mut presser, &mut []);

    let mut seen = Vec::new();
    for press in 1..=2 {
        presser.press("patina-r7-predicted:roll").unwrap();
        let shown = support::presser_part(&presser, DICE).expect("the presser's dice");
        let (mine, spread) = dice(&shown);
        assert_eq!(mine[0], press, "press {press} shown at once: {mine:?}");
        for drawn in &mine[1..] {
            assert!((1..=1_000_000).contains(drawn), "{mine:?}");
        }
        assert!((0.9..=1.1).contains(&spread), "{spread}");
        support::until_answered(&mut server, &mut presser, &mut []);
        let held = support::part(&mut server, me, DICE);
        assert_eq!(
            held, shown,
            "press {press}: the server drew what the presser drew"
        );
        let kept = support::part(&mut server, me, "patina-r7-predicted:dice");
        let mut at = 0;
        assert!(
            (1..=1_000_000).contains(&int_at(&kept, &mut at)),
            "the block drew the world's on the server"
        );
        support::quiet(&mut presser);
        seen.push(mine);
    }
    assert_ne!(seen[0][1..], seen[1][1..], "a second press draws afresh");
    assert!(
        support::notices(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );
    server.shutdown().unwrap();
}
