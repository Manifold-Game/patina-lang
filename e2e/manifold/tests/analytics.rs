//! TIER-2 A4 end to end, in a headless Manifold server with a viewing player's machine:
//! `analytics.emit` from server code and from client code, recorded by the session as
//! a host's sink gets them. One mod, written here: the realm's carrier emits a wave's
//! end once, and the player's body, on the player's machine, a shop's opening once.
//!
//! The headless viewer doesn't send its client's events to the server, as the native
//! client does; the test reads them from the client world's outbox, where the engine
//! puts what client code emits.

mod support;

use manifold_mod_test::{
    AnalyticsEvent, AnalyticsOutbox, EventSource, FieldValue, ModTest, ServeOptions, Server,
    Viewer, ViewerOptions,
};
use support::{Session, player_pack, write};

const MOD: &str = "patina-analytics";
const PACK: &str = "patina-e2e-analytics";
const DT: f32 = 1.0 / 60.0;

const MANIFEST: &str = r#"[package]
id = "patina-analytics"
name = "patina-analytics"
display_name = "Patina analytics"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_analytics.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// On the realm's carrier: a wave's end, once.
component Waves {
    sync var runs = 0

    on every 1s {
        runs += 1
        if runs == 2 {
            analytics.emit("wave.end", wave: 3, won: true, left: 2.5s, gold: 1.5, who: "bo")
        }
    }
}

// On the body, on the player's own machine: a shop's opening, once.
client component Shop {
    var sent = 0

    on frame {
        if entity == me && sent == 0 {
            analytics.emit("shop.open", tab: "towers")
            sent = 1
        }
    }
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-analytics:realm",
    scope: Realm("manifold:default"),
    components: ["patina-analytics:waves"],
)
"#;

const PARTS: &[&str] = &["patina-analytics:shop"];

fn run(server: &mut Server, viewer: &mut Viewer, n: u32) {
    for _ in 0..n {
        server.step_with_viewers(&mut [], &mut [viewer], 1).unwrap();
        viewer.frame(DT);
    }
}

#[test]
fn an_event_from_server_and_client_code_is_recorded() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/waves.pta", SCRIPT);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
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
    let events = server.analytics().expect("the session's analytics");
    let mut viewer = server
        .join_viewer("Bo", ViewerOptions { player_model: None })
        .expect("a player joins");
    viewer.world_mut().insert_resource(AnalyticsOutbox::default());
    run(&mut server, &mut viewer, 60 * 5);
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let mods: Vec<AnalyticsEvent> = events
        .try_iter()
        .filter(|e| e.name.starts_with("patina-analytics:"))
        .collect();
    eprintln!("A4: {mods:#?}");
    let wave: Vec<&AnalyticsEvent> = mods
        .iter()
        .filter(|e| e.name == "patina-analytics:wave.end")
        .collect();
    assert_eq!(wave.len(), 1, "one wave's end: {mods:#?}");
    let w = wave[0];
    assert_eq!(w.source, EventSource::Server);
    assert_eq!(w.fields.get("wave"), Some(&FieldValue::Int(3)));
    assert_eq!(w.fields.get("won"), Some(&FieldValue::Bool(true)));
    assert_eq!(w.fields.get("left"), Some(&FieldValue::Float(2.5)));
    assert_eq!(w.fields.get("gold"), Some(&FieldValue::Float(1.5)));
    assert_eq!(w.fields.get("who"), Some(&FieldValue::Text("bo".into())));
    assert_eq!(w.fields.len(), 5);
    // Client code's, on the player's machine.
    let client = viewer
        .world()
        .resources_ref()
        .get::<AnalyticsOutbox>()
        .drain(0);
    eprintln!("A4, client: {client:#?}");
    assert_eq!(client.len(), 1, "one shop's opening: {client:#?}");
    assert_eq!(client[0].name, "patina-analytics:shop.open");
    assert_eq!(
        client[0].fields.get("tab"),
        Some(&FieldValue::Text("towers".into()))
    );
    let problems = viewer.problems();
    assert!(problems.is_empty(), "{problems:#?}");
    server.shutdown().unwrap();
}
