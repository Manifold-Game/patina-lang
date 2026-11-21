//! screens-text-1 in the engine (`specs/screens-text-1.md`): the test mod
//! `tests/mods/patina-screens-text`.
//!
//! - `a_blocks_use_opens_its_screen_for_the_player` (I1): a jar's use opens its screen
//!   about its own cell (`player.open_screen(@…:jar, on: block)`), for the player who
//!   used it.
//! - `a_block_screen_draws_its_record` (I1, ignored on the engine's ask E1): the
//!   screen reaches the player's machine, whose screen check doesn't know block
//!   components yet.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_world::{BlockPos, WorldSpaceId};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-screens-text";
const PACK: &str = "patina-e2e-screens-text";
const JAR: &str = "patina-screens-text:jar";
/// The jar's screen (`assets/ui/screens/jar.ui.ron`), keyed as its block is.
const JAR_SCREEN: &str = "patina-screens-text:jar";
const DT: f32 = 1.0 / 60.0;

struct Rig {
    _session: Session,
    server: Server,
    /// A whole client: it draws, and runs the screens a server opens.
    viewer: Viewer,
    /// Its connection and its body.
    peer: u64,
    body: u64,
    at: glam::Vec3,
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
    player_pack(&pack, PACK, &[], true);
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
        .join_viewer("Reader", ViewerOptions { player_model: None })
        .expect("a player joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 60)
        .unwrap();
    let peer = viewer.player_id().expect("joined");
    let body = support::body_of(&mut server, peer).expect("the player's body");
    let at = support::position(&mut server, body);
    Rig {
        _session: session,
        server,
        viewer,
        peer,
        body,
        at,
        _tmp: tmp,
    }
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

    /// The cell `dx` blocks along x from the player's feet.
    fn cell(&self, dx: i32) -> [i32; 3] {
        [
            self.at.x.floor() as i32 + dx,
            self.at.y.floor() as i32,
            self.at.z.floor() as i32,
        ]
    }

    fn put(&mut self, pos: [i32; 3], name: &str) {
        self.server.set_block(pos, name).unwrap();
        self.step(2);
        assert_eq!(self.server.block_at(pos).unwrap().as_deref(), Some(name));
    }

    /// The player uses the block at `pos`, as the engine queues a use.
    fn use_block(&mut self, pos: [i32; 3]) {
        let (peer, body) = (self.peer, self.body);
        let heard = self
            .server
            .with_world(move |world| {
                let at = BlockPos::new(pos[0], pos[1], pos[2]);
                let value =
                    manifold_server_state::script_edit::block_at(world, WorldSpaceId::DEFAULT, at)
                        .expect("a block there");
                manifold_server_state::block_events::queue_use(
                    world,
                    WorldSpaceId::DEFAULT,
                    at,
                    value,
                    body,
                    peer,
                )
            })
            .unwrap();
        assert!(heard, "a handler hears the use");
    }

    /// Whether the jar's screen is open for the player, and whether it is about the
    /// cell at `pos`, as the server holds them.
    fn screen_open(&mut self, pos: [i32; 3]) -> (bool, bool) {
        self.server
            .with_world(move |world| {
                use manifold_server_state::screens::{has_open_on_block, is_open};
                let uuid = world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .next()
                    .expect("a player")
                    .persistent_uuid
                    .0;
                let player = manifold_engine::visibility::PlayerKey(uuid);
                (
                    is_open(world, player, JAR_SCREEN),
                    has_open_on_block(world, &player, WorldSpaceId::DEFAULT, pos),
                )
            })
            .unwrap()
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

/// I1: placed, a jar fills itself once, so its record is on its cell; the player's use
/// fills it again and opens its screen about that cell for them.
#[test]
fn a_blocks_use_opens_its_screen_for_the_player() {
    let mut r = rig();
    let at = r.cell(3);
    r.put(at, JAR);
    assert_eq!(r.screen_open(at), (false, false), "not yet");
    r.use_block(at);
    r.step(4);
    r.no_problems();
    assert_eq!(
        r.screen_open(at),
        (true, true),
        "open for the player, about the jar's cell"
    );
    r.server.shutdown().unwrap();
}

/// I1 on the player's machine: the screen the server opened reaches it, about the
/// jar's cell, and the engine's screen check takes its binding of the jar's contents.
/// Ignored on the engine's ask E1 (`specs/screens-text-1-engine-asks.md`): the
/// client's check builds its view from entity components alone.
#[test]
#[ignore = "engine ask E1: the client's screen check knows no block components (screens-text-1)"]
fn a_block_screen_draws_its_record() {
    let mut r = rig();
    let at = r.cell(3);
    r.put(at, JAR);
    r.use_block(at);
    r.step(6);
    let world = r.viewer.world();
    let screens = world.resource::<manifold_client_state::screens::ClientScreens>();
    let open = screens.open();
    assert_eq!(
        open.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(),
        [JAR_SCREEN],
        "the jar's screen reached the player's machine"
    );
    // The client's load check, as it makes the screen's tree.
    let source = screens.docs[JAR_SCREEN].source.clone();
    let Ok(manifold_ui_protocol::ScreenDocument::Screen { root, subject, .. }) =
        manifold_ui_protocol::screen::parse_screen(&source)
    else {
        panic!("the jar's screen parses as a screen");
    };
    let mut view = manifold_client_state::screens::schema_view(world);
    view.screen_subject = subject.component().cloned();
    let errors = manifold_client_state::screens::check_screen(&view, &root);
    assert_eq!(errors, Vec::<String>::new(), "its binding is known");
    r.server.shutdown().unwrap();
}
