//! Worlds made at runtime and the experience's own components (O8, dec:120-131;
//! experience-worlds): the test mod `tests/mods/patina-worlds`.
//!
//! - `a_lever_opens_a_crypt_sends_its_user_and_closes_it`: a use of the lever opens a
//!   crypt (`realm.open_world`); the next finds it open and listed
//!   (`experience.worlds(kind)`), reads its own watch (`crypt.WorldWatch`), which heard
//!   it open, and sends the player there (`player.send_to`); the next closes it, and
//!   the one after reads that its watch heard `closing` while it was still readable;
//!   after the grace the experience's ledger (`experience.Ledger`) heard it close
//!   (`world_closed`) and the player's moves (`player_changed_world`: there and home).
//! - The breaker's run opens a crypt and then fails (the crypt has no components until
//!   the run succeeds, and reading one fails it): the crypt never opens, so the lever's
//!   crypt is the only one listed.
//! - `a_counter_reaches_its_realms_own_tally`: a counter's use reads and adds to the
//!   tally of the realm its world is in (`realm.Tally`), on the default realm's carrier.

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-worlds";
const PACK: &str = "patina-e2e-worlds";
const LEVER: &str = "patina-worlds:lever";
const BREAKER: &str = "patina-worlds:breaker";
const LEVER_PUBLIC: &str = "patina-worlds:lever--public";
const COUNTER: &str = "patina-worlds:counter";
const COUNTER_PUBLIC: &str = "patina-worlds:counter--public";

/// The lever's synced part: what each use saw.
#[derive(Debug, Default, PartialEq)]
struct Seen {
    step: i64,
    listed: i64,
    open: i64,
    opened_seen: i64,
    closing_seen: i64,
    closed_seen: i64,
    moves_seen: i64,
}

fn seen(server: &mut Server, lever: u64) -> Seen {
    let b = support::part_or_none(server, lever, LEVER_PUBLIC).unwrap_or_default();
    if b.is_empty() {
        return Seen::default();
    }
    let mut at = 0;
    let mut int = || support::int_at(&b, &mut at);
    Seen {
        step: int(),
        listed: int(),
        open: int(),
        opened_seen: int(),
        closing_seen: int(),
        closed_seen: int(),
        moves_seen: int(),
    }
}

fn serve(tmp: &std::path::Path) -> (Server, Client, u64, glam::Vec3) {
    let booted = ModTest::at(tmp.join(MOD))
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut player = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = player
            .player_id()
            .and_then(|id| support::body_of(&mut server, id));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut player], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step(20).unwrap();
    let at = support::position(&mut server, body);
    (server, player, body, at)
}

fn step(server: &mut Server, player: &mut Client, ticks: u32) {
    server.step_with(&mut [player], ticks).unwrap();
}

#[test]
fn a_lever_opens_a_crypt_sends_its_user_and_closes_it() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let (mut server, mut player, body, at) = serve(tmp.path());
    let rate = support::tick_rate(&mut server);
    let lever = support::spawn(&mut server, LEVER, at + glam::Vec3::new(2.0, 0.0, 2.0));
    let breaker = support::spawn(&mut server, BREAKER, at + glam::Vec3::new(-2.0, 0.0, 2.0));
    server.step_with(&mut [&mut player], 4).unwrap();

    // The breaker's run opens a crypt and fails: nothing opens.
    support::use_entity(&mut server, body, breaker);
    step(&mut server, &mut player, 10);
    let problems = support::notices(&mut server);
    assert!(
        problems.iter().any(|p| p.contains("isn't open")),
        "the breaker's run failed: {problems:#?}"
    );

    // 1: open a crypt. It opens once the run succeeds, at the tick's end.
    support::use_entity(&mut server, body, lever);
    step(&mut server, &mut player, 10);
    assert_eq!(seen(&mut server, lever).step, 1);

    // 2: it is open and the only crypt (the breaker's never opened); its own watch
    // heard it open; the player goes there.
    support::use_entity(&mut server, body, lever);
    step(&mut server, &mut player, 10);
    let two = seen(&mut server, lever);
    assert_eq!(
        (two.step, two.listed, two.open, two.opened_seen),
        (2, 1, 1, 1),
        "{two:?}"
    );

    // 3: close it. 4: its watch heard `closing` while it was still readable.
    support::use_entity(&mut server, body, lever);
    step(&mut server, &mut player, 4);
    support::use_entity(&mut server, body, lever);
    step(&mut server, &mut player, 4);
    let four = seen(&mut server, lever);
    assert_eq!(
        (four.step, four.open, four.closing_seen),
        (4, 0, 1),
        "closing, not open, and its watch heard it: {four:?}"
    );

    // After the grace (10 s by default) it is closed: the ledger heard it close, and the
    // player's two moves (into the crypt, and home when it closed).
    step(&mut server, &mut player, 12 * rate);
    support::use_entity(&mut server, body, lever);
    step(&mut server, &mut player, 4);
    let five = seen(&mut server, lever);
    assert_eq!(
        (five.step, five.listed, five.open, five.closed_seen),
        (5, 0, 0, 1),
        "{five:?}"
    );
    assert!(five.moves_seen >= 2, "there and home: {five:?}");
    let problems = support::notices(&mut server);
    assert!(
        problems.iter().all(|p| p.contains("isn't open")),
        "only the breaker's failure: {problems:#?}"
    );
    server.shutdown().unwrap();
}

/// The counter's synced `seen`: the tally it read, plus its own use.
fn counted(server: &mut Server, counter: u64) -> i64 {
    let b = support::part_or_none(server, counter, COUNTER_PUBLIC).unwrap_or_default();
    if b.is_empty() {
        return 0;
    }
    let mut at = 0;
    support::int_at(&b, &mut at)
}

#[test]
fn a_counter_reaches_its_realms_own_tally() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let (mut server, mut player, body, at) = serve(tmp.path());
    let counter = support::spawn(&mut server, COUNTER, at + glam::Vec3::new(2.0, 0.0, 2.0));
    server.step_with(&mut [&mut player], 4).unwrap();

    // Each use reads the realm's tally, as the uses before it left it, and adds one.
    for n in 1..=3 {
        support::use_entity(&mut server, body, counter);
        step(&mut server, &mut player, 10);
        assert_eq!(counted(&mut server, counter), n, "use {n}");
    }
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no run failed: {problems:#?}");
    server.shutdown().unwrap();
}
