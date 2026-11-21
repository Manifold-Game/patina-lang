//! items-screens-1 in the engine (`specs/items-screens-1.md`): the test mod
//! `tests/mods/patina-screens`, a book on every player's body.
//!
//! - a press opens a screen about the player (`player.open_screen`), the next closes
//!   it (`has_screen_open`, `close_screen`), and `on screen_closed` is heard on the
//!   player's body (I1);
//! - client code draws a green line 3 px wide and words in yellow on top (I6);
//! - a server `on release` is given how long the key was held, and `world.trace`
//!   finds the floor under the body (I4, I5).
//!
//! Not here: `requests.send` from client code. The harness's machines never send
//! what client code queues (`script_requests::drain` is the native and browser
//! hosts'), so it is tested on the scripted host only (items-screens-1 ask E4).

mod support;

use manifold_client_state::overlay::protocol::{Color, FrameShape};
use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-screens";
const READ: &str = "patina-screens:read";
const DT: f32 = 1.0 / 60.0;

/// The book's parts and the client component's on every player's body.
const PARTS: &[&str] = &[
    "patina-screens:book",
    "patina-screens:book--public",
    "patina-screens:book_hud",
];

struct Rig {
    _session: Session,
    server: Server,
    presser: Presser,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let standins = repo().join("tests/mods/base-standins");
    let mut session = Session::open(&dir, std::slice::from_ref(&standins));
    let book = session.file("book.pta");
    session.save("book.pta", &book).expect("the book compiles");
    let players = tmp.path().join("patina-e2e-screens");
    player_pack(&players, "patina-e2e-screens", PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&standins)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-screens:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Reader",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    Rig {
        _session: session,
        server,
        presser,
        _tmp: tmp,
    }
}

/// The book's synced vars on the presser's body, as its machine has them: opens,
/// closes, the time held (seconds) and the floor's depth (metres).
fn book(presser: &Presser) -> Option<(i64, i64, f64, f64)> {
    let bytes = support::presser_part(presser, "patina-screens:book--public")?;
    let mut at = 0;
    let mut varint = || {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = bytes[at];
            at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    };
    let zig = |v: u64| ((v >> 1) as i64) ^ -((v & 1) as i64);
    let opens = zig(varint());
    let closes = zig(varint());
    let f = |k: usize| f64::from_le_bytes(bytes[k..k + 8].try_into().unwrap());
    Some((opens, closes, f(at), f(at + 8)))
}

impl Rig {
    /// `n` frames, a tick after each.
    fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.presser.frame(DT);
            self.server
                .step_with_pressers(&mut [], &mut [&mut self.presser], 1)
                .unwrap();
        }
    }
}

impl Rig {
    /// Press the key for one tick, let it go, and wait a while.
    fn press(&mut self) {
        self.presser.hold(&[READ]).unwrap();
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], 1)
            .unwrap();
        self.presser.idle();
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], 20)
            .unwrap();
    }
}

#[test]
fn a_press_opens_a_screen_about_the_player_the_next_closes_it_and_it_is_heard() {
    let mut r = rig();
    r.press();
    let notices = support::notices(&mut r.server);
    assert!(notices.is_empty(), "{notices:?}");
    let (opens, closes, ..) = book(&r.presser).expect("the book's synced part");
    assert_eq!((opens, closes), (1, 0), "opened, not closed");
    // The next press finds it open and closes it: heard on the body.
    r.press();
    let (opens, closes, ..) = book(&r.presser).unwrap();
    assert_eq!((opens, closes), (1, 1), "closed once and heard");
    let notices = support::notices(&mut r.server);
    assert!(notices.is_empty(), "{notices:?}");
}

#[test]
fn client_code_draws_in_a_colour_a_width_and_words() {
    let mut r = rig();
    r.press();
    r.frames(5);
    r.presser.frame(DT);
    let shapes = r.presser.shapes(MOD);
    let line = shapes.iter().find_map(|s| match &s.shape {
        FrameShape::Line { style, .. } => Some(style.clone()),
        _ => None,
    });
    let style = line.expect("a line");
    assert_eq!(style.edge, Color::Srgba8([0x50, 0xc8, 0x50, 0xff]), "green");
    assert_eq!(style.width_px, 3.0);
    let label = shapes.iter().find_map(|s| match &s.shape {
        FrameShape::Label { document, .. } => Some(document.clone()),
        _ => None,
    });
    let doc = label.expect("words");
    let run = &doc.lines[0].runs[0];
    assert_eq!(run.text, "opened 1");
    assert_eq!(run.color, [0xf0, 0xd8, 0x40, 0xff], "yellow");
}

#[test]
fn a_server_release_is_given_how_long_and_a_trace_finds_the_floor() {
    let mut r = rig();
    for _ in 0..12 {
        r.presser.hold(&[READ]).unwrap();
        r.server
            .step_with_pressers(&mut [], &mut [&mut r.presser], 1)
            .unwrap();
    }
    r.presser.idle();
    r.server
        .step_with_pressers(&mut [], &mut [&mut r.presser], 30)
        .unwrap();
    let (_, _, held, depth) = book(&r.presser).expect("the book's synced part");
    assert!(held > 0.2 && held < 1.0, "held for about 12 ticks: {held}");
    assert!(
        depth > 0.5 && depth < 2.5,
        "the floor is under the body: {depth}"
    );
}
