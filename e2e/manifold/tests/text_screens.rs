//! Text and synced maps, end to end (round 5, text-screens), on the engine with
//! `diagnostics.log-text` (screens-text-1 E5):
//!
//! - a text printed reaches the server's script log as its message's key and
//!   arguments (`<mod>.text.t… {n: 3}`), its words staying the catalog's;
//! - a synced map sends only the entries that changed: a change to one entry of a
//!   50-entry map reaches a player as one element change, not the map again.
//!
//! One mod (`patina-e2e-texts`): a `Board` whose first use prints a text and fills
//! its synced map, and whose next uses change one entry.

mod support;

use manifold_mod_test::{Client, ModTest, Server};
use manifold_mod_test::{ReceivedKind, ServeOptions};
use support::{Session, home, player_pack, write};

const MOD: &str = "patina-e2e-texts";
const PACK: &str = "patina-e2e-texts-holders";

const SCRIPT: &str = "component Board {
    sync var scores: [int: int] = [:]

    on use(by: Entity) {
        if scores.count == 0 {
            let n = 3
            let said: text = \"{n} petals\"
            print(said)
            for i in 1..50 {
                scores[i] = i * 1000
            }
        } else {
            scores[7, or: 0] += 1
        }
    }
}
";

fn a_mod(dir: &std::path::Path) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{MOD}\"
name = \"{MOD}\"
display_name = \"{MOD}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{}.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
",
            MOD.replace('-', "_")
        ),
    );
    write(dir, "scripts/main.pta", SCRIPT);
}

/// This mod's script log lines.
fn lines(server: &mut Server) -> Vec<String> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .logs()
                .filter(|l| l.module.as_str() == MOD)
                .map(|l| l.message.clone())
                .collect()
        })
        .unwrap()
}

/// What `client` received of the component with wire handle `h`: its snapshots' and
/// its element changes' messages and bytes.
fn received(client: &Client, h: u16) -> ((u64, u64), (u64, u64)) {
    let of = |k| {
        client
            .received()
            .get(&k)
            .map(|r| (r.messages, r.bytes))
            .unwrap_or_default()
    };
    (of(ReceivedKind::Snapshot(h)), of(ReceivedKind::Elements(h)))
}

#[test]
fn a_printed_text_shows_its_key_and_a_synced_map_sends_the_entry_that_changed() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    a_mod(&dir);
    Session::open(&dir, &[]).build().expect("the board builds");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,\n    components: {{\n        \"manifold-sim:position\": (),\n        \"{MOD}:board\": (),\n        \"{MOD}:board--public\": (),\n    }})\n"
        ),
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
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
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let public = format!("{MOD}:board--public");
    let h = server
        .component_handle(&public)
        .unwrap()
        .expect("the board's public part is replicated");

    // The first use prints its text and fills the map.
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 6).unwrap();
    let key = support::text_key(&dir, MOD, "{ $n } petals");
    assert_eq!(lines(&mut server), [format!("{key} {{n: 3}}")]);
    let filled = support::part(&mut server, rig, &public);
    assert!(filled.len() > 150, "fifty entries: {} bytes", filled.len());
    let sent = support::sent(&mut server, &ada, &public);
    assert_eq!(sent.len(), 1, "ada sees the board");
    assert_eq!(sent[0].1, filled, "ada holds the filled map");

    // A change to one entry is one element change, a fraction of the map, and no
    // snapshot.
    let (snapshots, elements) = received(&ada, h);
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 6).unwrap();
    let (snapshots_after, elements_after) = received(&ada, h);
    assert_eq!(snapshots_after, snapshots, "no snapshot for one entry");
    assert_eq!(elements_after.0, elements.0 + 1, "one element change");
    let bytes = elements_after.1 - elements.1;
    assert!(
        bytes * 4 < filled.len() as u64,
        "{bytes} bytes for one entry, against {} for the map",
        filled.len()
    );
    // And ada holds the map with that entry changed.
    let changed = support::part(&mut server, rig, &public);
    assert_ne!(changed, filled);
    assert_eq!(support::sent(&mut server, &ada, &public)[0].1, changed);
    server.shutdown().unwrap();
}
