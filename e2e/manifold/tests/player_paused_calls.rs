//! A paused call on a player's body survives a rejoin and a restart, as one on any
//! other entity does (decided by the owner 2026-11-15, the engine's D80), in a
//! headless Manifold server.
//!
//! The mod is written here: one component, `Pocket`, on every player's body. Its timer
//! runs once, marks that it started, and waits four seconds before it marks that it
//! woke. That wait is a call paused on the player's body. The player leaves while it
//! waits and joins again as themselves, or the server stops and starts over the same
//! saves while it waits; the call goes on in the body that comes back.

mod support;

use std::path::{Path, PathBuf};

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-d80";
const PACK: &str = "patina-d80-pack";
const POCKET: &str = "patina-d80:pocket";
const POCKET_PUBLIC: &str = "patina-d80:pocket--public";

const MOD_TOML: &str = r#"[package]
id = "patina-d80"
name = "patina-d80"
display_name = "Patina D80"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_d80.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

/// The body's component: its timer's first run starts a four-second wait, and only
/// that run gets past `started`, so `woke` is set by the call that paused and by no
/// other.
const POCKET_PTA: &str = "component Pocket {
    var naps = 0
    sync var started = 0
    sync var woke = 0

    on every 1s {
        if started == 0 {
            started = 1
            wait 4s
            naps += 1
            woke = 1
        }
    }
}
";

/// The mod, built, and the players' pack whose bodies carry `Pocket`.
struct Rig {
    _session: Session,
    tmp: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(MOD);
        support::write(&dir, "mod.toml", MOD_TOML);
        support::write(&dir, "scripts/pocket.pta", POCKET_PTA);
        let mut session = Session::open(&dir, &[]);
        session
            .build()
            .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
        player_pack(&tmp.path().join(PACK), PACK, &[POCKET, POCKET_PUBLIC], true);
        Rig {
            _session: session,
            tmp,
        }
    }

    fn saves(&self) -> PathBuf {
        self.tmp.path().join("saves")
    }

    /// A development session of the mod and the pack, over `saves` when given.
    fn serve(&self, saves: Option<&Path>) -> Server {
        let booted = ModTest::at(self.tmp.path().join(MOD))
            .with_dev_mod(self.tmp.path().join(PACK))
            .boot()
            .expect("the mods boot");
        let mut options = ServeOptions::default()
            .development()
            .fill_block(format!("{PACK}:floor"));
        if let Some(saves) = saves {
            options = options.saves_in(saves);
        }
        booted.serve_with(options).expect("a development session")
    }
}

/// `client`'s body, once the server has spawned it.
fn body(server: &mut Server, client: &mut Client) -> u64 {
    for _ in 0..400 {
        if let Some(body) = client.player_id().and_then(|p| support::body_of(server, p)) {
            return body;
        }
        server.step_with(&mut [&mut *client], 1).unwrap();
    }
    panic!("no body for the player");
}

/// `Pocket`'s synced vars on `body`: (started, woke).
fn pocket(server: &mut Server, body: u64) -> (i64, i64) {
    let bytes = support::part(server, body, POCKET_PUBLIC);
    let at = &mut 0;
    let started = support::int_at(&bytes, at);
    let woke = support::int_at(&bytes, at);
    (started, woke)
}

/// Ticks with `client` until `Pocket` on `body` reads `want`, at most `limit`: the
/// ticks it took.
fn until(
    server: &mut Server,
    client: &mut Client,
    body: u64,
    want: (i64, i64),
    limit: u32,
) -> Option<u32> {
    for n in 0..=limit {
        if pocket(server, body) == want {
            return Some(n);
        }
        server.step_with(&mut [&mut *client], 1).unwrap();
    }
    None
}

/// Ada joins and her body's timer starts its wait: her body, and the wait, owned by
/// the body.
fn waiting(server: &mut Server, ada: &mut Client) -> u64 {
    let rate = support::tick_rate(server);
    let body = body(server, ada);
    assert!(
        until(server, ada, body, (1, 0), 3 * rate).is_some(),
        "the timer started its wait: {:?}",
        pocket(server, body)
    );
    let calls = support::tasks(server, MOD);
    let owner = support::durable(server, body);
    assert_eq!(calls.len(), 1, "one paused call: {calls:?}");
    assert_eq!(calls[0].0, owner, "paused on her body");
    body
}

/// A player leaves while a call on their body waits, and joins again as themselves:
/// the call left with them (nothing of it in the world while they are away, past its
/// time), and it goes on in the body that comes back, due at once.
#[test]
fn a_paused_call_on_a_players_body_survives_a_rejoin() {
    let rig = Rig::new();
    let mut server = rig.serve(None);
    let rate = support::tick_rate(&mut server);
    let mut ada = server.join("ada").expect("ada joins");
    let body = waiting(&mut server, &mut ada);
    let lasting = support::durable(&mut server, body);

    let identity = ada.identity();
    ada.leave();
    for _ in 0..400 {
        if !support::alive(&mut server, body) {
            break;
        }
        server.step(1).unwrap();
    }
    assert!(!support::alive(&mut server, body), "her body left with her");
    assert!(
        support::tasks(&mut server, MOD).is_empty(),
        "the call left with her"
    );
    // Away, past the four seconds.
    server.step(6 * rate).unwrap();

    let mut back = server.join_as("ada", &identity).expect("ada joins again");
    let body = self::body(&mut server, &mut back);
    assert_eq!(
        support::durable(&mut server, body),
        lasting,
        "the same body"
    );
    let (started, _) = pocket(&mut server, body);
    assert_eq!(started, 1, "her record kept `started`");
    let took = until(&mut server, &mut back, body, (1, 1), rate);
    assert!(
        took.is_some(),
        "the call woke, due at once: {:?}, calls {:?}",
        pocket(&mut server, body),
        support::tasks(&mut server, MOD)
    );
    assert!(support::tasks(&mut server, MOD).is_empty(), "and finished");
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    back.leave();
    server.shutdown().expect("a clean shutdown");
}

/// The same through a save, a stop and a start over the same saves, the player still
/// on when the server stops: the call is in their record, and goes on when they join
/// the new process as themselves.
#[test]
fn a_paused_call_on_a_players_body_survives_a_restart_and_a_rejoin() {
    let rig = Rig::new();
    let saves = rig.saves();
    let mut server = rig.serve(Some(&saves));
    let rate = support::tick_rate(&mut server);
    let mut ada = server.join("ada").expect("ada joins");
    let body = waiting(&mut server, &mut ada);
    let lasting = support::durable(&mut server, body);
    let identity = ada.identity();
    server.shutdown().expect("a clean shutdown saves the world");
    drop(ada);

    let mut server = rig.serve(Some(&saves));
    let mut back = server.join_as("ada", &identity).expect("ada joins again");
    let body = self::body(&mut server, &mut back);
    assert_eq!(
        support::durable(&mut server, body),
        lasting,
        "the same body"
    );
    let (started, woke) = pocket(&mut server, body);
    assert_eq!((started, woke), (1, 0), "back, still waiting");
    let calls = support::tasks(&mut server, MOD);
    assert_eq!(calls.len(), 1, "the call is back: {calls:?}");
    assert_eq!(calls[0].0, lasting, "on her body");
    // The world's clock stopped with the server: the rest of the four seconds.
    let took = until(&mut server, &mut back, body, (1, 1), 6 * rate);
    assert!(
        took.is_some(),
        "the call woke: {:?}, calls {:?}",
        pocket(&mut server, body),
        support::tasks(&mut server, MOD)
    );
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    back.leave();
    server.shutdown().expect("a clean shutdown");
}
