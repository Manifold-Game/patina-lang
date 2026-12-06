//! Optionals whose none is a value their type never takes, synced, as a screen reads
//! them (R9-4; the owner's decision, 2026-12-05), on the test mod
//! `tests/mods/patina-r10-lang` (`scripts/keeper.pta`, `assets/ui/screens/keeper.ui.ron`),
//! drawn on a player's machine (`manifold-mod-test`'s `Viewer`). A `Task?`, a placed
//! thing's `Team?` and `Marker?`, and a handle's `WorldSpace?` travel as the engine's
//! `Option`, so a screen reads none as nothing: `Ne` and `Lt` with it are false and
//! `Present` doesn't hold, where each once read as the value its type never takes
//! (0, which differs from 100 and is less). A task and a space that are there read as
//! their values.
//!
//! - `a_niche_optional_holding_none_reads_as_nothing_on_a_screen`
//! - `a_niche_optional_holding_a_value_reads_as_it_on_a_screen`

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_ui_runtime::ScreenPart;
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-r10-lang";
const PACK: &str = "patina-e2e-r10-lang";
const PARTS: &[&str] = &["patina-r10-lang:keeper", "patina-r10-lang:keeper--public"];
const DT: f32 = 1.0 / 60.0;

struct Rig {
    _session: Session,
    server: Server,
    viewer: Viewer,
    peer: u64,
    body: u64,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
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
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut viewer = server
        .join_viewer("Viewer", ViewerOptions { player_model: None })
        .expect("a player joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 60)
        .unwrap();
    let peer = viewer.player_id().expect("joined");
    let body = support::body_of(&mut server, peer).expect("the player's body");
    let mut rig = Rig {
        _session: session,
        server,
        viewer,
        peer,
        body,
        _tmp: tmp,
    };
    rig.step(10);
    rig
}

impl Rig {
    /// `n` ticks, each with a frame on the player's machine after it.
    fn step(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [], &mut [&mut self.viewer], 1)
                .unwrap();
            self.viewer.frame(DT);
        }
    }

    /// Open the mod's screen `name` on the player's machine, about them.
    fn open(&mut self, name: &str) {
        manifold_client_state::screens::open_local(
            self.viewer.world(),
            &format!("{MOD}:{name}"),
            manifold_ui_protocol::ScreenSubjectWire::Me,
        )
        .expect("the screen opens on the player's machine");
        self.step(4);
    }

    /// Each label the mod's screen `name` shows.
    fn labels(&self, name: &str) -> Vec<String> {
        self.viewer
            .screen_parts(&format!("{MOD}:{name}"))
            .into_iter()
            .filter_map(|p| match p {
                ScreenPart::Label(t) => Some(t.to_string()),
                _ => None,
            })
            .collect()
    }

    /// The player asks request `name` of the mod's component `component` on `target`.
    fn request(&mut self, target: u64, component: &str, name: &str) {
        let key = format!("{MOD}:{component}");
        let name = name.to_string();
        let peer = self.peer;
        self.server
            .with_world(move |world| {
                let uuid = world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.player_id == peer)
                    .map(|e| e.persistent_uuid.0)
                    .expect("connected");
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    manifold_ecs::Entity::from_bits(target).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world,
                    peer,
                    uuid,
                    subject,
                    &key,
                    &name,
                    Vec::new(),
                    false,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap()
            .expect("asked");
        self.step(4);
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

/// The labels of the four optionals' comparisons and presence.
fn of_niches(shown: &[String]) -> Vec<String> {
    shown.iter().filter(|l| *l != "level ne").cloned().collect()
}

/// [R9-4, D7] Each optional holds none: no `Ne` or `Lt` with it holds and none is
/// present, though `level ne` does, so the screen is read.
#[test]
fn a_niche_optional_holding_none_reads_as_nothing_on_a_screen() {
    let mut r = rig();
    r.open("keeper");
    r.no_problems();
    let shown = r.labels("keeper");
    assert!(shown.iter().any(|l| l == "level ne"), "{shown:?}");
    assert_eq!(of_niches(&shown), Vec::<String>::new(), "{shown:?}");
    r.server.shutdown().unwrap();
}

/// [R9-4] A task started and the world's space kept: each is its value on the screen,
/// present and unlike 100; the team and the marker still read as nothing.
#[test]
fn a_niche_optional_holding_a_value_reads_as_it_on_a_screen() {
    let mut r = rig();
    let body = r.body;
    r.request(body, "keeper", "begin");
    r.step(10);
    r.no_problems();
    r.open("keeper");
    let shown = of_niches(&r.labels("keeper"));
    for there in ["task ne", "task present", "space ne", "space present"] {
        assert!(shown.iter().any(|l| l == there), "{there}: {shown:?}");
    }
    for none in ["team", "marker"] {
        assert!(
            !shown.iter().any(|l| l.starts_with(none)),
            "{none}: {shown:?}"
        );
    }
    r.server.shutdown().unwrap();
}
