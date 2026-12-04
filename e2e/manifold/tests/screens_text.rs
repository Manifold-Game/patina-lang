//! screens-text-1 in the engine (`specs/screens-text-1.md`): the test mod
//! `tests/mods/patina-screens-text`.
//!
//! - `a_blocks_use_opens_its_screen_for_the_player` (I1): a jar's use opens its screen
//!   about its own cell (`player.open_screen(@…:jar, on: block)`), for the player who
//!   used it.
//! - `a_block_screen_draws_its_record` (I1): the screen reaches the player's machine,
//!   whose screen check takes its binding of the jar's component.
//! - `a_tell_reaches_the_player_as_the_mods_message` (I2, I3): the jar's use tells
//!   the player three texts (words; words with a number; a countdown, a time put in
//!   as a span), which arrive as the mod's messages, their keys those of the catalog
//!   its build wrote, whose words are the script's.
//! - `a_screen_counts_down_on_the_players_clock` (E4): the kettle's use sets the
//!   player's `Brew.ready_at` (a `Moment?`, which a block's cell can't keep) to now
//!   plus 30 s and opens a screen about the player that shows the time left (`Until`),
//!   drawn from their machine's clock: 0:30 with that clock at the use, 0:20 ten seconds
//!   on with no step of the server, 0:00 once it has passed.
//! - `client_code_asks_whether_its_machine_has_a_screen_open` (client-screen-open):
//!   the player's machine draws a marker while it has the brew's countdown open
//!   (`me.has_screen_open` in client code, the engine's `is-open-local`): not before
//!   the kettle's use, once the server's open reaches it, and not after the player
//!   closes it.
//! - `a_block_screen_opens_in_the_run_that_writes_its_record` (the engine's E2): a
//!   crock, which writes nothing when placed, fills its contents and opens its screen in
//!   its first use's run; the screen opens about it.
//! - `a_block_hears_its_screen_close` (the engine's E3): the server closing the crock's
//!   screen runs the crock's `on screen_closed` on its cell, which fills it once more.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_world::{BlockPos, WorldSpaceId};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-screens-text";
const PACK: &str = "patina-e2e-screens-text";
const JAR: &str = "patina-screens-text:jar";
/// The jar's screen (`assets/ui/screens/jar.ui.ron`), keyed as its block is.
const JAR_SCREEN: &str = "patina-screens-text:jar";
const KETTLE: &str = "patina-screens-text:kettle";
const CROCK: &str = "patina-screens-text:crock";
/// The contents' synced part, kept on a jar's or a crock's cell.
const CONTENTS: &str = "patina-screens-text:contents--public";
/// The brew's countdown (`assets/ui/screens/brew.ui.ron`), a screen about the player.
const BREW_SCREEN: &str = "patina-screens-text:brew";
/// The player's brew, on their body.
const BREW: &str = "patina-screens-text:brew";
/// The brew's marker, client code on their body.
const BREW_HUD: &str = "patina-screens-text:brew_hud";
const DT: f32 = 1.0 / 60.0;

struct Rig {
    _session: Session,
    server: Server,
    /// A whole client: it draws, and runs the screens a server opens.
    viewer: Viewer,
    /// Its connection, and its body with the body's lasting id.
    peer: u64,
    body: (u64, u64),
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The mod built under `tmp`, served with a floor and bodies for its players.
fn boot(tmp: &std::path::Path) -> (Session, Server) {
    let dir = tmp.join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.join(PACK);
    player_pack(&pack, PACK, &[BREW, BREW_HUD], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    (session, server)
}

/// The jar placed `dx` blocks from `at` and used by the player `(peer, body)`, the body
/// with its lasting id.
fn use_jar(server: &mut Server, at: glam::Vec3, dx: i32, peer: u64, body: (u64, u64)) -> [i32; 3] {
    let pos = [
        at.x.floor() as i32 + dx,
        at.y.floor() as i32,
        at.z.floor() as i32,
    ];
    server.set_block(pos, JAR).unwrap();
    server.step(2).unwrap();
    let heard = server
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
    pos
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let (session, mut server) = boot(tmp.path());
    let mut viewer = server
        .join_viewer("Reader", ViewerOptions { player_model: None })
        .expect("a player joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 60)
        .unwrap();
    let peer = viewer.player_id().expect("joined");
    let entity = support::body_of(&mut server, peer).expect("the player's body");
    let at = support::position(&mut server, entity);
    let body = (entity, support::durable(&mut server, entity));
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
                let player: manifold_engine::visibility::PlayerKey = uuid;
                (
                    is_open(world, player, JAR_SCREEN),
                    has_open_on_block(world, &player, WorldSpaceId::DEFAULT, pos),
                )
            })
            .unwrap()
    }

    /// How many times the block at `pos` was filled, from its record on the server
    /// (`None`: no record written).
    fn fills(&mut self, pos: [i32; 3]) -> Option<i64> {
        self.server
            .with_world(move |world| {
                manifold_server_state::script_edit::component_at(
                    world,
                    WorldSpaceId::DEFAULT,
                    BlockPos::new(pos[0], pos[1], pos[2]),
                    CONTENTS,
                )
                .expect("a loaded cell")
            })
            .unwrap()
            .map(|bytes| support::int_at(&bytes, &mut 0))
    }

    /// The server closes the jar's screen for the player.
    fn close_screen(&mut self) {
        let closed = self
            .server
            .with_world(|world| {
                let uuid = world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .next()
                    .expect("a player")
                    .persistent_uuid
                    .0;
                manifold_server_state::screens::close(world, uuid, JAR_SCREEN)
            })
            .unwrap();
        assert!(closed, "the screen was open");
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
#[test]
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

/// I2: the jar's use tells the player two texts: words, and words with a number. Each
/// arrives as the mod's message (a harness's client records a message by its key),
/// keyed as the catalog the build wrote keys the script's words. The number is put
/// in on the player's machine; the harness records no message's arguments (the
/// engine's ask E7).
#[test]
fn a_tell_reaches_the_player_as_the_mods_message() {
    let tmp = tempfile::tempdir().unwrap();
    let (_session, mut server) = boot(tmp.path());
    let mut client = server.join("Reader").expect("a player joins");
    server.step_with(&mut [&mut client], 60).unwrap();
    let peer = client.player_id().expect("joined");
    let entity = support::body_of(&mut server, peer).expect("the player's body");
    let at = support::position(&mut server, entity);
    let body = (entity, support::durable(&mut server, entity));
    use_jar(&mut server, at, 3, peer, body);
    server.step_with(&mut [&mut client], 10).unwrap();
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    let dir = tmp.path().join(MOD);
    let told: Vec<&str> = client.messages().iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        told,
        [
            support::text_key(&dir, MOD, "The jar is filled").as_str(),
            support::text_key(&dir, MOD, "{ $spoons } spoonfuls went in").as_str(),
            // I3: the countdown in text, its span an argument.
            support::text_key(&dir, MOD, "Full again in { $left }").as_str(),
        ],
        "told as the mod's messages"
    );
    server.shutdown().unwrap();
}

/// E4: a live countdown. The kettle's use sets the player's `ready_at` to the server's
/// `now()` plus 30 s, read here as the world's real time on the tick the use ran. The
/// screen about the player counts down to it from their machine's clock (pinned here),
/// with no message from the server: the clock alone moves it.
#[test]
fn a_screen_counts_down_on_the_players_clock() {
    let mut r = rig();
    let at = r.cell(3);
    r.put(at, KETTLE);
    r.use_block(at);
    // The use runs in the next tick; `now()` is that tick's real time.
    r.step(1);
    let used_at = r
        .server
        .read_world(|world| {
            world
                .resource::<manifold_engine::world::RealTime>()
                .now_ms()
        })
        .unwrap() as i64;
    r.step(6);
    r.no_problems();
    let full_at = used_at + 30_000;
    // The text as read, without the marks that isolate an argument's direction.
    let shown = |r: &mut Rig, clock: i64| -> Vec<String> {
        r.viewer.set_clock(clock);
        r.viewer
            .screen_text(BREW_SCREEN)
            .into_iter()
            .map(|t| {
                t.chars()
                    .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
                    .collect()
            })
            .collect()
    };
    let texts = shown(&mut r, used_at);
    assert_eq!(texts, ["0:30"], "at the use");
    // Ten seconds on the player's clock, the server not stepped.
    assert_eq!(shown(&mut r, used_at + 10_000), ["0:20"]);
    assert_eq!(shown(&mut r, full_at), ["0:00"], "at the moment");
    assert_eq!(shown(&mut r, full_at + 5_000), ["0:00"], "past it");
    r.server.shutdown().unwrap();
}

/// Client code asks this machine whether it has a screen open (client-screen-open,
/// decided under the owner's delegation, 2026-12-04): the brew's countdown, opened by
/// the server for the player, is open on their machine once the open reaches it, and
/// not once the player closes it.
#[test]
fn client_code_asks_whether_its_machine_has_a_screen_open() {
    let mut r = rig();
    r.step(2);
    assert!(r.viewer.shapes(MOD).is_empty(), "no countdown open yet");
    let at = r.cell(3);
    r.put(at, KETTLE);
    r.use_block(at);
    r.step(6);
    r.no_problems();
    assert!(r.viewer.problems().is_empty(), "{:#?}", r.viewer.problems());
    assert!(
        !r.viewer.shapes(MOD).is_empty(),
        "the countdown is open on this machine"
    );
    let open = r
        .viewer
        .world()
        .resource::<manifold_client_state::screens::ClientScreens>()
        .open();
    let brew = open
        .iter()
        .find(|s| s.key == BREW_SCREEN)
        .cloned()
        .expect("the countdown");
    manifold_client_state::screens::close_by_player(r.viewer.world(), &brew);
    r.step(2);
    assert!(r.viewer.shapes(MOD).is_empty(), "closed: no marker");
    assert!(r.viewer.problems().is_empty(), "{:#?}", r.viewer.problems());
    r.server.shutdown().unwrap();
}

/// The engine's E2: a crock writes nothing when placed, so the run of its first use is
/// the one that writes its record, and the screen it opens there opens on it.
#[test]
fn a_block_screen_opens_in_the_run_that_writes_its_record() {
    let mut r = rig();
    let at = r.cell(3);
    r.put(at, CROCK);
    assert_eq!(r.fills(at), None, "no record yet");
    r.use_block(at);
    r.step(4);
    r.no_problems();
    assert_eq!(r.fills(at), Some(1), "its use wrote it");
    assert_eq!(
        r.screen_open(at),
        (true, true),
        "open for the player, about the crock's cell"
    );
    r.server.shutdown().unwrap();
}

/// The engine's E3: the server closing the crock's screen runs the crock's
/// `on screen_closed` on its cell, which fills it once more.
#[test]
fn a_block_hears_its_screen_close() {
    let mut r = rig();
    let at = r.cell(3);
    r.put(at, CROCK);
    r.use_block(at);
    r.step(4);
    assert_eq!(r.screen_open(at), (true, true), "open");
    assert_eq!(r.fills(at), Some(1));
    r.close_screen();
    r.step(4);
    r.no_problems();
    assert_eq!(r.screen_open(at), (false, false), "closed");
    assert_eq!(r.fills(at), Some(2), "the crock heard its close");
    r.server.shutdown().unwrap();
}
