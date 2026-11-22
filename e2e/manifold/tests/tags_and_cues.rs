//! tags-and-cues in the engine (`specs/tags-and-cues.md`; the owner's calls of
//! 2026-11-21): the test mod `tests/mods/patina-tags`, a cloak and a hum on every
//! player's body.
//!
//! - A press adds a tag to the presser's body through predicted code
//!   (`entity.tags.add`, the reaction's `set-tag`), both machines alike; the server's
//!   code reads it (`entity.tags.contains`, `entity#has-tag`); the next press removes
//!   it (`tags.remove`). That press is predicted wrong on the presser's machine, which
//!   never receives the body's owner tags: the engine's gap, pinned here (ask E1).
//! - Client code keeps the cue it played while the body is hidden (`Cue?`) and stops
//!   that cue when the body shows again (`cue.stop()`).

mod support;

use manifold_mod_test::{ModTest, PlayedCue, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-tags";
const CLOAK: &str = "patina-tags:cloak";
const DT: f32 = 1.0 / 60.0;

/// The cloak's parts and the client component's on every player's body.
const PARTS: &[&str] = &[
    "patina-tags:cloak",
    "patina-tags:cloak--public",
    "patina-tags:hum",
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
    session.build().expect("the mod compiles");
    let players = tmp.path().join("patina-e2e-tags");
    player_pack(&players, "patina-e2e-tags", PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&standins)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-tags:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Cloaked",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    support::watch(&mut server, &mut presser, &mut []);
    Rig {
        _session: session,
        server,
        presser,
        _tmp: tmp,
    }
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

    /// Press the cloak's key for one tick, let it go, and play a while.
    fn press(&mut self) {
        self.presser.hold(&[CLOAK]).unwrap();
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], 1)
            .unwrap();
        self.presser.idle();
        self.frames(40);
    }
}

/// The body's owner tags (`Tracked<OwnerTags>`) in `world`, or `None` when it has none.
fn owner_tags(world: &manifold_ecs::VoxelWorld, entity: u64) -> Option<Vec<String>> {
    let e = manifold_ecs::Entity::from_bits(entity)?;
    let tags = world
        .hecs_ref()
        .get::<&manifold_ecs::Tracked<manifold_gameplay::tags::OwnerTags>>(e.0)
        .ok()?;
    Some(tags.get().tags().iter().map(|t| format!("{t:?}")).collect())
}

/// What the presser's machine took back since the last call, and why: the reactions
/// undone, and each divergence and problem there, in words.
fn said(presser: &mut Presser) -> Vec<String> {
    let mut out: Vec<String> = presser
        .take_undone()
        .into_iter()
        .map(|(tick, seq)| format!("undone: input tick {tick}, seq {seq}"))
        .collect();
    out.extend(
        presser
            .divergences()
            .into_iter()
            .map(|p| format!("diverged: {}", p.reason)),
    );
    out.extend(
        presser
            .local_problems()
            .into_iter()
            .map(|p| format!("problem: {}", p.reason)),
    );
    out
}

/// The cloak's synced vars on the presser's body, as its machine has them: whether
/// the server saw the tag, and how many presses.
fn cloak(presser: &Presser) -> Option<(bool, i64)> {
    let bytes = support::presser_part(presser, "patina-tags:cloak--public")?;
    let seen = bytes[0] == 1;
    let mut at = 1;
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let b = bytes[at];
        at += 1;
        v |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    Some((seen, ((v >> 1) as i64) ^ -((v & 1) as i64)))
}

#[test]
fn a_press_tags_the_body_the_server_reads_it_and_a_kept_cue_stops() {
    let mut r = rig();
    r.frames(10);
    assert_eq!(cloak(&r.presser), Some((false, 0)), "not hidden yet");
    r.presser.take_cues();

    // Hidden: the tag added through the press, read by the server.
    r.press();
    let first = said(&mut r.presser);
    // Each machine's view of the body's owner tags (the engine's `OwnerTags`), which a
    // press on the presser's machine reads.
    let me = r.presser.local_player().expect("the presser's body").entity;
    let mine = owner_tags(r.presser.world(), me);
    let player = r.presser.player_id().expect("the presser's player");
    let body = support::body_of(&mut r.server, player).expect("the body");
    let theirs = r
        .server
        .with_world(move |world| owner_tags(world, body))
        .unwrap();
    let views =
        format!("after the first press, the presser's view {mine:?}, the server's {theirs:?}");
    assert_eq!(
        cloak(&r.presser),
        Some((true, 1)),
        "the server's code reads the tag the press added; {:?}",
        support::problems(&mut r.server)
    );
    // This machine's client code plays the hum, and keeps it.
    let cues = r.presser.take_cues();
    let hums: Vec<u64> = cues
        .played
        .iter()
        .filter_map(|c| match c {
            PlayedCue::Sound { id, key } if key == "base:frost_cast" => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(hums.len(), 1, "one hum, played once: {cues:?}");
    assert!(cues.stopped.is_empty(), "{cues:?}");

    // Shown: the tag removed, and the hum it kept stopped.
    r.press();
    let second = said(&mut r.presser);
    assert_eq!(cloak(&r.presser), Some((false, 2)), "the tag removed");
    let cues = r.presser.take_cues();
    assert_eq!(cues.stopped, hums, "the hum it kept, stopped: {cues:?}");
    assert!(cues.played.is_empty(), "no hum while shown: {cues:?}");

    // The first press: both machines changed the tag alike.
    assert!(
        first.is_empty(),
        "the first press, predicted alike: {first:#?}"
    );
    // The second press is taken back while the engine keeps the body's owner tags from
    // its player's machine (tags-and-cues' engine ask E1): the server has the tag the
    // first press added, the presser's machine has no owner tags at all, so it predicts
    // "add" where the server removes. When the engine sends the view, this fails:
    // delete these lines then, and `second` must be empty.
    assert_eq!(theirs.as_ref().map(Vec::len), Some(1), "{views}");
    assert_eq!(
        mine, None,
        "the presser's view arrived: engine ask E1 is done; {views}"
    );
    assert_eq!(second.len(), 2, "{second:#?}");
    assert!(second[0].starts_with("undone: "), "{second:#?}");
    assert!(
        second[1].contains("(a tag set on this machine)")
            && second[1].contains("(a tag cleared on the server)"),
        "{second:#?}"
    );
    // Nothing else: the server's log holds that one divergence, from the presser's
    // machine, and no failed run.
    let problems = support::problems(&mut r.server);
    assert!(
        problems
            .iter()
            .all(|p| p.reason.contains("(a tag set on this machine)")),
        "{problems:#?}"
    );
}
