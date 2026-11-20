//! lang-core-3 I4c (`specs/lang-core-3.md`): waiting for an event, in a headless
//! Manifold server, on the engine's task event waits (E1, `task_event_waits`).
//!
//! The world's `Listener` waits four ways, each in a task it starts on its first
//! tick or when a player joins:
//! - for its `Bell`'s `rang`, which gives its value;
//! - for an event that never comes, `at_most:` half a second;
//! - in a race, with `bell.rang` as an arm against thirty seconds;
//! - for `opened` of the `Door` on a player's body (an entity value).
//!
//! The mod is written here.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-core3e";
const PACK: &str = "patina-core3e-pack";
const LISTENER: &str = "patina-core3e:listener";
const LISTENER_PUBLIC: &str = "patina-core3e:listener--public";

const MOD_TOML: &str = r#"[package]
id = "patina-core3e"
name = "patina-core3e"
display_name = "Patina lang-core-3 event waits"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_core3e.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const WORLD: &str = r#"ScopeComponents(
    id: "patina-core3e:world",
    scope: World,
    components: ["patina-core3e:bell", "patina-core3e:listener"],
)
"#;

const SRC: &str = "component Bell {
    sync var rings = 0
    event rang(n: int)
    event never

    on every 1s {
        rings += 1
        emit rang(n: rings)
    }
}

component Door {
    sync var opens = 0
    event opened

    on every 1s {
        opens += 1
        emit opened
    }
}

component Listener {
    needs bell: Bell
    var started = false
    sync var heard = 0
    sync var heard_n = 0
    sync var timed_out = 0
    sync var raced = 0
    sync var door_seen = 0

    on tick {
        if !started {
            started = true
            start listen()
            start limited()
            start race()
        }
    }

    on player_joined(player: Player with Door) {
        start watch(player)
    }

    fn listen() {
        let n = wait bell.rang
        heard += 1
        heard_n = n
    }

    fn limited() {
        let came = wait bell.never, at_most: 0.5s
        if !came {
            timed_out += 1
        }
    }

    fn race() {
        let r = wait first {
            bell.rang => 1
            30s => 2
        }
        raced = r
    }

    fn watch(p: Player with Door) {
        let came = wait p.Door.opened
        if came {
            door_seen += 1
        }
    }
}
";

struct Rig {
    _session: Session,
    server: Server,
    _ada: manifold_mod_test::Client,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(&dir, "data/scope_components/world.ron", WORLD);
    support::write(&dir, "scripts/events.pta", SRC);
    let mut session = Session::open(&dir, &[]);
    session.build().expect("the mod compiles");
    player_pack(
        &tmp.path().join(PACK),
        PACK,
        &["patina-core3e:door", "patina-core3e:door--public"],
        true,
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 5).unwrap();
    Rig {
        _session: session,
        server,
        _ada: ada,
        _tmp: tmp,
    }
}

/// The entity carrying `Listener`.
fn listener(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(LISTENER);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(manifold_ecs::Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
        .expect("the world's carrier")
}

/// `Listener`'s synced vars: heard, heard_n, timed_out, raced, door_seen.
fn heard(server: &mut Server) -> [i64; 5] {
    let c = listener(server);
    let b = support::part(server, c, LISTENER_PUBLIC);
    let at = &mut 0;
    let mut ints = [0; 5];
    for i in &mut ints {
        *i = support::int_at(&b, at);
    }
    ints
}

#[test]
fn a_task_waits_for_events_and_gets_their_values() {
    let mut r = rig();
    let rate = support::tick_rate(&mut r.server);
    // Waiting: each of the four lists its event, none every tick.
    let waits = support::tasks(&mut r.server, MOD);
    eprintln!(
        "waiting: {:?}",
        waits
            .iter()
            .map(|(_, t)| (t.events.len(), t.wake.at_tick.is_some(), t.wake.every_tick))
            .collect::<Vec<_>>()
    );
    assert_eq!(waits.len(), 4, "{waits:#?}");
    assert!(waits.iter().all(|(_, t)| t.events.len() == 1), "{waits:#?}");
    assert!(waits.iter().all(|(_, t)| !t.wake.every_tick), "{waits:#?}");
    let [heard0, ..] = heard(&mut r.server);
    assert_eq!(heard0, 0, "no ring yet");
    // Three seconds: the bell rings, the door opens, half a second runs out.
    r.server.step(3 * rate).unwrap();
    let [heard, heard_n, timed_out, raced, door_seen] = heard(&mut r.server);
    eprintln!(
        "heard {heard} (ring {heard_n}), timed out {timed_out}, raced {raced}, door {door_seen}"
    );
    assert_eq!(heard, 1, "the wait ended once");
    assert!(heard_n >= 1, "with the ring's value: {heard_n}");
    assert_eq!(timed_out, 1, "an event that never comes runs out of time");
    assert_eq!(raced, 1, "the event arm won");
    assert_eq!(door_seen, 1, "an entity value's event came");
    assert!(support::tasks(&mut r.server, MOD).is_empty());
    assert!(support::problems(&mut r.server).is_empty());
}
