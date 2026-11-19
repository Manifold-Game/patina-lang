//! N08 end to end, in a headless Manifold server: a request's strings are the
//! client's bytes, which the engine passes to the mod unread. A string that isn't
//! UTF-8 would make a handler trap once it reaches the host (here a `print`, through
//! the canonical ABI); the mod refuses the request before its handler runs, and its
//! log says why, at the handler.
//!
//! - `a_request_string_that_is_not_utf8_is_refused_with_words`: "Zoë" from client
//!   code and "中" from a screen run the handler; bytes that aren't UTF-8 in either
//!   form (a byte no character starts with, a surrogate) change nothing, make no
//!   script problem, and leave a warning naming the request.

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const MOD: &str = "patina-strprobe";
const PACK: &str = "patina-e2e-strprobe";
const KEY: &str = "patina-strprobe:namer";

const MANIFEST: &str = r#"[package]
id = "patina-strprobe"
name = "patina-strprobe"
display_name = "Patina request strings probe"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_strprobe.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// N08: a request that carries a string, printed (so it reaches the host).
component Namer {
    var renames = 0
    var characters = 0

    on request rename(player: Player, to: string) {
        print("renamed to {to}")
        renames += 1
        characters += to.length
    }
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-strprobe:realm",
    scope: Realm("manifold:default"),
    components: ["patina-strprobe:namer"],
)
"#;

struct Rig {
    server: Server,
    _tmp: tempfile::TempDir,
    _session: Session,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/namer.pta", SCRIPT);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the probe compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    Rig {
        server,
        _tmp: tmp,
        _session: session,
    }
}

/// A client joined, with its body arrived: the client, its connection id and its
/// lasting player id.
fn join(server: &mut Server, name: &str) -> (Client, u64, [u8; 16]) {
    let mut client = server.join(name).expect("joins");
    let player = client.player_id().expect("accepted");
    for _ in 0..400 {
        server.step_with(&mut [&mut client], 1).unwrap();
        if support::body_of(server, player).is_some() {
            break;
        }
    }
    assert!(support::body_of(server, player).is_some(), "a body");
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
    (client, player, uuid)
}

/// The realm carrier of `manifold:default`, which carries the namer.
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

/// `rename` with `values`, from client code or a screen, then a few ticks.
fn rename(
    server: &mut Server,
    client: &mut Client,
    (peer, uuid, carrier): (u64, [u8; 16], u64),
    values: Vec<u8>,
    screen: bool,
) {
    server
        .with_world(move |world| {
            let subject = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(carrier).unwrap(),
            );
            manifold_server_state::script_host::requests::submit(
                world, peer, uuid, subject, KEY, "rename", values, screen,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap()
        .expect("the engine takes the request (it doesn't read its values)");
    server.step_with(&mut [client], 4).unwrap();
}

/// A client's string value: its length, then its bytes.
fn string(bytes: &[u8]) -> Vec<u8> {
    let mut b = vec![bytes.len() as u8];
    b.extend_from_slice(bytes);
    b
}

/// A screen's values: a list of one `Str` (4).
fn from_screen(bytes: &[u8]) -> Vec<u8> {
    let mut b = vec![1, 4];
    b.extend(string(bytes));
    b
}

/// The namer's `renames` and `characters`.
fn namer(server: &mut Server, carrier: u64) -> (i64, i64) {
    let bytes = support::part(server, carrier, KEY);
    let mut at = 0;
    let renames = support::int_at(&bytes, &mut at);
    (renames, support::int_at(&bytes, &mut at))
}

/// The server's script log lines of this mod: their level and words.
fn lines(server: &mut Server) -> Vec<(String, String)> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .logs()
                .filter(|l| l.module.as_str() == MOD)
                .map(|l| (format!("{:?}", l.level), l.message.clone()))
                .collect()
        })
        .unwrap()
}

#[test]
fn a_request_string_that_is_not_utf8_is_refused_with_words() {
    let mut r = rig();
    let (mut ada, peer, uuid) = join(&mut r.server, "ada");
    r.server.step_with(&mut [&mut ada], 10).unwrap();
    let carrier = realm_carrier(&mut r.server);
    let to = (peer, uuid, carrier);
    rename(&mut r.server, &mut ada, to, string("Zoë".as_bytes()), false);
    rename(
        &mut r.server,
        &mut ada,
        to,
        from_screen("中".as_bytes()),
        true,
    );
    assert_eq!(namer(&mut r.server, carrier), (2, 4), "both ran");
    // Not UTF-8: a byte no character starts with, from client code; a surrogate,
    // from a screen.
    rename(&mut r.server, &mut ada, to, string(b"Z\xffe"), false);
    rename(
        &mut r.server,
        &mut ada,
        to,
        from_screen(b"\xed\xa0\x80"),
        true,
    );
    assert_eq!(namer(&mut r.server, carrier), (2, 4), "neither ran");
    let problems = support::notices(&mut r.server);
    assert!(problems.is_empty(), "nothing trapped: {problems:#?}");
    let lines = lines(&mut r.server);
    eprintln!("N08: the mod's log: {lines:#?}");
    let words = patina_manifold::requests::not_utf8_words("Namer", "rename");
    let refused: Vec<&(String, String)> = lines.iter().filter(|l| l.1 == words).collect();
    assert_eq!(refused.len(), 2, "the words once a request: {lines:#?}");
    assert!(refused.iter().all(|l| l.0 == "Warn"), "{refused:#?}");
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.1.starts_with("renamed to"))
            .count(),
        2,
        "{lines:#?}"
    );
    r.server.shutdown().unwrap();
}
