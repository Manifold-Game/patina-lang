//! `docs/patina-1.0.md` 166 and 167, in a headless Manifold server.
//!
//! - **166 (M3):** a call on another entity's function that waits makes the caller wait,
//!   as one task. The world's `Lever` calls `player.Bell.toll(1)` when a player joins:
//!   `Bell` is on every player's body, and `toll` waits a second twice before it answers.
//!   The caller wakes with the answer; removing `Bell` from the body while it tolls
//!   cancels the caller with it, whose `defer` runs, and nothing is answered.
//!
//! The mod is written here: `Bell` on every player's body, `Lever` the world's.

mod support;

use std::path::Path;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-m3";
const PACK: &str = "patina-m3-pack";
const BELL: &str = "patina-m3:bell";
const BELL_PUBLIC: &str = "patina-m3:bell--public";
const LEVER: &str = "patina-m3:lever";
const LEVER_PUBLIC: &str = "patina-m3:lever--public";

const MOD_TOML: &str = r#"[package]
id = "patina-m3"
name = "patina-m3"
display_name = "Patina M3"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_m3.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const WORLD: &str = r#"ScopeComponents(
    id: "patina-m3:world",
    scope: World,
    components: ["patina-m3:lever"],
)
"#;

/// `Bell` on a player's body: `toll` waits a second, tolls, waits again, tolls, and
/// answers how many times it has tolled.
const BELL_PTA: &str = "component Bell {
    var rung = 0
    sync var tolls = 0

    pub fn toll(times: int) -> int {
        wait 1s
        tolls += times
        wait 1s
        tolls += times
        rung += 1
        return tolls
    }
}
";

/// The world's `Lever`: when a player joins it calls their `Bell.toll`, which waits,
/// and keeps the answer; its `defer` runs however the handler ends.
const LEVER_PTA: &str = "component Lever {
    var pulls = 0
    sync var asked = 0
    sync var heard = 0
    sync var cleaned = 0

    on player_joined(player: Player) {
        asked += 1
        defer {
            cleaned += 1
        }
        heard = player.Bell.toll(1)
        pulls += 1
    }
}
";

/// The mod built, its players' pack (bodies that carry `Bell`) and the session they
/// boot in, with Ada joined and her body there.
struct Rig {
    _session: Session,
    _tmp: tempfile::TempDir,
    server: Server,
    ada: Client,
    body: u64,
    rate: u32,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(&dir, "data/scope_components/world.ron", WORLD);
    support::write(&dir, "scripts/bell.pta", BELL_PTA);
    support::write(&dir, "scripts/lever.pta", LEVER_PTA);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[BELL, BELL_PUBLIC], true);
    let mut server = serve(&dir, &tmp.path().join(PACK));
    let rate = support::tick_rate(&mut server);
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada.player_id().and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    Rig {
        _session: session,
        _tmp: tmp,
        server,
        ada,
        body: body.expect("ada's body"),
        rate,
    }
}

fn serve(dir: &Path, pack: &Path) -> Server {
    let booted = ModTest::at(dir)
        .with_dev_mod(pack)
        .boot()
        .expect("the mods boot");
    booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

/// The entity carrying part `key`.
fn carrier(server: &mut Server, key: &'static str) -> u64 {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .find(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the part's carrier")
}

/// `Lever`'s synced vars: (asked, heard, cleaned).
fn lever(server: &mut Server) -> (i64, i64, i64) {
    let c = carrier(server, LEVER);
    let b = support::part(server, c, LEVER_PUBLIC);
    let at = &mut 0;
    (
        support::int_at(&b, at),
        support::int_at(&b, at),
        support::int_at(&b, at),
    )
}

/// `Bell`'s `tolls` on `body`.
fn tolls(server: &mut Server, body: u64) -> i64 {
    let b = support::part(server, body, BELL_PUBLIC);
    support::int_at(&b, &mut 0)
}

impl Rig {
    /// Ticks until `Lever` reads `want`, at most `limit`: whether it did.
    fn until_lever(&mut self, want: (i64, i64, i64), limit: u32) -> bool {
        for _ in 0..=limit {
            if lever(&mut self.server) == want {
                return true;
            }
            self.server.step_with(&mut [&mut self.ada], 1).unwrap();
        }
        false
    }
}

/// 166: the lever's handler calls the bell on Ada's body, which waits twice; the
/// handler waits with it as one task (its own and the bell's, keyed to each other),
/// and wakes with the answer once the bell has tolled twice.
#[test]
fn a_call_on_another_entitys_waiting_function_makes_the_caller_wait() {
    let mut r = rig();
    assert!(
        r.until_lever((1, 0, 0), 2 * r.rate),
        "the lever asked: {:?}",
        lever(&mut r.server)
    );
    let calls = support::tasks(&mut r.server, MOD);
    assert_eq!(calls.len(), 2, "the caller's task and the bell's: {calls:?}");
    let owner = support::durable(&mut r.server, r.body);
    assert!(
        calls.iter().any(|(o, _)| *o == owner),
        "the bell's task is on Ada's body: {calls:?}"
    );
    // A second in: one toll, and the caller still waiting.
    let rate = r.rate;
    r.server.step_with(&mut [&mut r.ada], rate + rate / 4).unwrap();
    assert_eq!(tolls(&mut r.server, r.body), 1);
    assert_eq!(lever(&mut r.server), (1, 0, 0), "still waiting");
    // Another: the answer, and the handler's end.
    assert!(
        r.until_lever((1, 2, 1), 2 * r.rate),
        "the caller woke with the answer: {:?}",
        lever(&mut r.server)
    );
    assert_eq!(tolls(&mut r.server, r.body), 2);
    assert!(support::tasks(&mut r.server, MOD).is_empty(), "both ended");
    let problems = support::problems(&mut r.server);
    assert!(problems.is_empty(), "{problems:#?}");
}

/// 166: removing `Bell` from Ada's body while it tolls stops every part of the call:
/// the bell's task ends with its component, the waiting handler is cancelled with it,
/// its `defer` runs, and it never hears an answer.
#[test]
fn removing_the_component_a_waiting_call_runs_in_cancels_the_caller() {
    let mut r = rig();
    assert!(
        r.until_lever((1, 0, 0), 2 * r.rate),
        "the lever asked: {:?}",
        lever(&mut r.server)
    );
    assert_eq!(support::tasks(&mut r.server, MOD).len(), 2);
    let body = r.body;
    r.server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(body).unwrap();
            let mut bag = world
                .get_component_mut::<manifold_engine::DynComponents>(e)
                .expect("the body's components");
            for key in [BELL, BELL_PUBLIC] {
                bag.remove(patina_manifold::decls::type_id(key));
            }
        })
        .unwrap();
    assert!(
        r.until_lever((1, 0, 1), 3 * r.rate),
        "the caller was cancelled and cleaned up: {:?}",
        lever(&mut r.server)
    );
    let rate = r.rate;
    r.server.step_with(&mut [&mut r.ada], 2 * rate).unwrap();
    assert_eq!(lever(&mut r.server), (1, 0, 1), "and never answered");
    assert!(support::tasks(&mut r.server, MOD).is_empty(), "both ended");
}
