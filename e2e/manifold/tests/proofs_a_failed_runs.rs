//! Decided rules of "Events and functions", "Entities, players and teams" and
//! "Networking and UI" (docs/decisions.md) that only the engine shows: what a failed
//! run leaves behind, and what `player.online` answers at run time. The components are
//! added to `tests/mods/patina-probes` and run on posts in a headless server with one
//! player, used as the interaction system decides a use.
//!
//! - `a_failed_run_raises_spawns_and_tells_nothing`: a run that fails after `emit`,
//!   `tell` and `world.spawn` has its event dropped (its handler never runs), its
//!   message unsent and its spawn undone, with its vars, while the same run that ends
//!   well does all three (A2, D4, D6, M7);
//! - `player_online_answers_at_run_time`: `player.online` is true for a connected
//!   player, and false for one kept in a var who has left.

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, ints, player_pack, repo};

const MOD_ID: &str = "patina-probes";

/// `Steady` and `Fumble` do the same, and `Fumble`'s run then overflows an int, a
/// fault that fails the run.
const FUMBLE: &str = "component Steady {
    event slipped()
    sync var heard = 0
    sync var tries = 0

    on use(player: Player) {
        tries += 1
        emit slipped()
        player.tell(\"Steadied\")
        world.spawn(@patina-probes:pebble, at: entity.position)
    }

    on slipped() {
        heard += 1
    }
}

component Fumble {
    event slipped()
    sync var heard = 0
    sync var tries = 0

    on use(player: Player) {
        tries += 1
        emit slipped()
        player.tell(\"Fumbled\")
        world.spawn(@patina-probes:pebble, at: entity.position)
        let big = 9223372036854775807
        tries = big * (tries + 1)
    }

    on slipped() {
        heard += 1
    }
}
";

/// `Roll` keeps who used it and asks each second whether they are online.
const ROLL: &str = "component Roll {
    sync var state = 0
    var who: Player? = none

    on use(player: Player) {
        who = player
        if player.online {
            state = 1
        }
    }

    on every 1s {
        if let p = who {
            if !p.online {
                state = 2
            }
        }
    }
}
";

fn post_of(name: &str) -> (String, String) {
    (
        format!("data/archetypes/{name}_post.ron"),
        format!(
            "Archetype(id: \"patina-probes:{name}_post\", persistence: Saved,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-gameplay:usable\": (action: \"patina-probes:use\",
            volumes: [(min: (-3.0, -2.0, -3.0), max: (3.0, 3.0, 3.0), reach: 6.0, from_inside: true)]),
        \"patina-probes:{name}\": (),
        \"patina-probes:{name}--public\": (),
    }})
"
        ),
    )
}

struct World {
    server: Server,
    ada: Client,
    user: u64,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The probes with `files` added, built by the driver, and a development session with
/// one player.
fn world_with(files: &[(String, String)]) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    for (rel, text) in files {
        support::write(&dir, rel, text);
    }
    Session::open(&dir, &[repo().join("tests/mods/base-standins")])
        .build()
        .unwrap_or_else(|e| panic!("the probes compile: {e:#?}"));
    let players = tmp.path().join("patina-e2e-probe");
    player_pack(&players, "patina-e2e-probe", &[], false);
    let booted = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut user = None;
    for _ in 0..400 {
        user = support::body_of(&mut server, ada.player_id().unwrap());
        if user.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let user = user.expect("ada's body");
    server.step_with(&mut [&mut ada], 5).unwrap();
    let at = support::position(&mut server, user);
    World {
        server,
        ada,
        user,
        at,
        _tmp: tmp,
    }
}

impl World {
    fn post(&mut self, archetype: &str) -> u64 {
        let post = support::spawn(
            &mut self.server,
            archetype,
            self.at + glam::Vec3::new(1.5, 0.0, 0.0),
        );
        self.step(2);
        post
    }

    fn step(&mut self, ticks: u32) {
        self.server.step_with(&mut [&mut self.ada], ticks).unwrap();
    }

    fn use_post(&mut self, post: u64) {
        support::use_entity(&mut self.server, self.user, post);
        self.step(2);
    }

    fn pebbles(&mut self) -> usize {
        self.server
            .entities_with("patina-probes:pebble")
            .unwrap()
            .len()
    }

    fn told(&self, words: &str) -> usize {
        self.ada
            .messages()
            .iter()
            .filter(|m| support::is_text(&m.text, words))
            .count()
    }
}

/// A failed run's effects are dropped with it [A2]: the event it emitted reaches no
/// handler [D4], the message it told is never sent [M7], the thing it spawned never
/// exists [D6], and its vars are as before; the same run ending well does all of them.
#[test]
fn a_failed_run_raises_spawns_and_tells_nothing() {
    // A player's run spawns only for a mod that asks for `entity.spawn`: the engine
    // refuses it at run time, as a node that depends on who caused the run [P0445].
    let toml = std::fs::read_to_string(repo().join("tests/mods/patina-probes/mod.toml"))
        .unwrap()
        .replace(
            "uses = [\"entity.others\", \"build.state\"]",
            "uses = [\"entity.others\", \"build.state\", \"entity.spawn\"]",
        );
    assert!(
        toml.contains("\"entity.spawn\""),
        "the probes ask for spawning"
    );
    let mut files = vec![
        ("mod.toml".to_string(), toml),
        ("scripts/fumble.pta".to_string(), FUMBLE.to_string()),
    ];
    files.push(post_of("steady"));
    files.push(post_of("fumble"));
    let mut w = world_with(&files);
    let steady = w.post("patina-probes:steady_post");
    let fumble = w.post("patina-probes:fumble_post");
    let before = w.pebbles();

    // The run that ends well: its handler heard the event, the player told, a pebble.
    w.use_post(steady);
    w.step(4);
    assert_eq!(
        ints(&support::part(
            &mut w.server,
            steady,
            "patina-probes:steady--public"
        )),
        [1, 1],
        "heard, tries: {:#?}",
        support::notices(&mut w.server)
    );
    assert_eq!(w.told("Steadied"), 1);
    assert_eq!(w.pebbles(), before + 1);

    // The run that fails: nothing of it is left.
    w.use_post(fumble);
    w.step(4);
    assert_eq!(
        ints(&support::part(
            &mut w.server,
            fumble,
            "patina-probes:fumble--public"
        )),
        [0, 0],
        "no handler heard the dropped event, and `tries` is undone"
    );
    assert_eq!(w.told("Fumbled"), 0, "a failed run sends no message");
    assert_eq!(w.pebbles(), before + 1, "a failed run spawns nothing");
    assert!(
        !support::notices(&mut w.server).is_empty(),
        "the failure is said"
    );
}

/// `player.online` is whether the player is connected, at run time: true as they use
/// the post, false once they have left, for the player kept in a var
/// [decided under the owner's delegation, 2026-11-15].
#[test]
fn player_online_answers_at_run_time() {
    let files = vec![
        ("scripts/roll.pta".to_string(), ROLL.to_string()),
        post_of("roll"),
    ];
    let mut w = world_with(&files);
    let second = support::tick_rate(&mut w.server);
    let roll = w.post("patina-probes:roll_post");
    w.use_post(roll);
    w.step(second + 2);
    assert_eq!(
        ints(&support::part(
            &mut w.server,
            roll,
            "patina-probes:roll--public"
        )),
        [1],
        "online as they use it, and still"
    );
    let World {
        mut server, ada, ..
    } = w;
    drop(ada);
    server.step(3 * second).unwrap();
    assert_eq!(
        ints(&support::part(
            &mut server,
            roll,
            "patina-probes:roll--public"
        )),
        [2],
        "the player kept in the var has left"
    );
}
