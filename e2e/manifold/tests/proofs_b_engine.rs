//! Decided rules of time and waiting that only a running engine shows
//! (decision-proofs, unit r4/proofs-b), on the test mod `tests/mods/patina-proofs-b`:
//!
//! - `now_runs_on_while_the_server_is_off_and_play_time_does_not`: the clock's
//!   `now()` counts the seconds the server was off; its `wait 20s` counts play time
//!   only, so it is still waiting when 20 real seconds have gone by. A restored copy
//!   doesn't start again.
//! - `a_held_world_holds_its_waits`: `/scripts hold` holds the clock's wait as a
//!   paused game does; `/scripts resume` lets it go on.
//! - `a_failed_start_is_tried_again_a_second_later`: a start that fails is undone
//!   and tried again a second later, not every tick; once it can, it runs once.
//! - `a_race_sees_an_event_its_call_waits_for_at_once`: a race over a call waiting
//!   for an event is looked at every tick: the event two seconds in wins it then,
//!   not at its time arm a minute later. And an event raised before its wait began
//!   is not seen.
//! - `two_arms_on_one_event_are_told_apart_by_the_raiser`: two doors raise one
//!   event; the arm on the door that raised it wins.
//! - `a_world_restored_from_a_save_is_never_held`: the world's ticker, restored,
//!   has started already and its timer runs at once.

mod support;

use manifold_engine::dyn_value::DynScalar;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-proofs-b";
const PACK: &str = "patina-e2e-proofs-b";

struct Rig {
    server: Server,
    player: Client,
    at: glam::Vec3,
    _session: Session,
    tmp: tempfile::TempDir,
}

fn serve(tmp: &std::path::Path) -> (Server, Client, glam::Vec3) {
    let booted = ModTest::at(tmp.join(MOD))
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut player = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = player
            .player_id()
            .and_then(|id| support::body_of(&mut server, id));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut player], 1).unwrap();
    }
    let body = body.expect("ada's body");
    server.step(20).unwrap();
    let at = support::position(&mut server, body);
    (server, player, at)
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let (server, player, at) = serve(tmp.path());
    Rig {
        server,
        player,
        at,
        _session: session,
        tmp,
    }
}

impl Rig {
    fn restart_after(self, off: std::time::Duration) -> Rig {
        let Rig {
            server,
            player,
            _session,
            tmp,
            ..
        } = self;
        drop(player);
        server.shutdown().unwrap();
        std::thread::sleep(off);
        let (server, player, at) = serve(tmp.path());
        Rig {
            server,
            player,
            at,
            _session,
            tmp,
        }
    }

    fn rate(&mut self) -> u32 {
        support::tick_rate(&mut self.server)
    }

    /// Step `secs` seconds of ticks, the player's messages handled.
    fn play(&mut self, secs: f32) {
        let ticks = (secs * self.rate() as f32).round() as u32;
        self.server
            .step_with(&mut [&mut self.player], ticks)
            .unwrap();
    }

    fn spawn(&mut self, archetype: &str, dx: f32) -> u64 {
        let at = self.at + glam::Vec3::new(dx, 0.0, 2.0);
        support::spawn(&mut self.server, &format!("{MOD}:{archetype}"), at)
    }

    fn ints(&mut self, entity: u64, part: &str) -> Vec<i64> {
        let b = support::part_or_none(&mut self.server, entity, &format!("{MOD}:{part}--public"))
            .unwrap_or_else(|| panic!("no `{part}` part"));
        let mut at = 0;
        let mut out = Vec::new();
        while at < b.len() {
            out.push(support::int_at(&b, &mut at));
        }
        out
    }

    fn by_id(&mut self, id: u64) -> Option<u64> {
        self.server
            .with_world(move |world| {
                manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
            })
            .unwrap()
    }

    fn no_problems(&mut self) {
        assert!(
            support::problems(&mut self.server).is_empty(),
            "{:#?}",
            support::notices(&mut self.server)
        );
    }
}

/// The engine's real time, which `now()` reads.
fn real_time(server: &mut Server) -> manifold_engine::world::real_time::RealTime {
    server
        .with_world(|world| *world.resource::<manifold_engine::world::real_time::RealTime>())
        .unwrap()
}

/// The machine's clock, in seconds since 1970.
fn machine_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

/// The clock's synced part: its starts, the seconds since its start by `now()`, and
/// whether its 20s wait finished.
#[derive(Debug)]
struct Clock {
    starts: i64,
    since: f64,
    waited: i64,
}

fn clock(r: &mut Rig, entity: u64) -> Clock {
    let b = support::part_or_none(&mut r.server, entity, &format!("{MOD}:clock--public"))
        .expect("a clock");
    let mut at = 0;
    Clock {
        starts: support::int_at(&b, &mut at),
        since: support::f64_at(&b, &mut at),
        waited: support::int_at(&b, &mut at),
    }
}

#[test]
fn now_runs_on_while_the_server_is_off_and_play_time_does_not() {
    let mut r = rig();
    let c = r.spawn("clock", 2.0);
    r.play(3.0);
    let before = clock(&mut r, c);
    assert_eq!(before.starts, 1, "{before:?}");
    assert!(before.since >= 1.0, "its timer reads now(): {before:?}");
    assert_eq!(before.waited, 0);
    let id = support::durable(&mut r.server, c);
    r.no_problems();

    // These ticks are stepped faster than real time, so the world's real time is
    // ahead of the machine's clock, and real time never goes backwards: the server
    // stays off that long and 8 seconds more, the 8 seconds `now()` must count.
    let ahead = real_time(&mut r.server).now_ms() as f64 / 1000.0 - machine_secs();
    let off = std::time::Duration::from_secs_f64(ahead.max(0.0) + 8.0);
    let mut r = r.restart_after(off);
    let c = r.by_id(id).expect("the clock was saved");
    let downtime = real_time(&mut r.server).downtime_ms() as f64 / 1000.0;
    assert!(
        downtime >= off.as_secs_f64(),
        "the engine counts the time the server was off: {downtime} s of {off:?}"
    );
    // Play time so far: about 3s, then 12 more: 15 of the wait's 20.
    r.play(12.0);
    let back = clock(&mut r, c);
    eprintln!("before {before:?}, ahead {ahead} s, off {off:?}, back {back:?}");
    assert_eq!(
        back.starts, 1,
        "a restored copy doesn't start again: {back:?}"
    );
    // `since` is written once a second, so it may be up to a second behind.
    let least = before.since + 12.0 + (off.as_secs_f64() - ahead) - 1.0;
    assert!(
        back.since >= least,
        "now() ran on while the server was off: {back:?}, at least {least} s"
    );
    assert_eq!(
        back.waited, 0,
        "play time stopped while it was off: {back:?}"
    );
    r.play(7.0);
    let done = clock(&mut r, c);
    assert_eq!(done.waited, 1, "20 seconds of play: {done:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_held_world_holds_its_waits() {
    let mut r = rig();
    let c = r.spawn("clock", 2.0);
    r.play(5.0);
    assert_eq!(clock(&mut r, c).waited, 0);
    r.player.send_console("/scripts hold");
    r.play(1.0);
    let held = clock(&mut r, c);
    // Held for longer than the wait has left.
    r.play(25.0);
    let still = clock(&mut r, c);
    eprintln!("held {held:?}, still {still:?}");
    assert_eq!(still.waited, 0, "a held world holds the wait: {still:?}");
    assert_eq!(still.since, held.since, "and its timer: {still:?}");
    r.player.send_console("/scripts resume");
    r.play(18.0);
    let on = clock(&mut r, c);
    assert_eq!(on.waited, 1, "resumed, the wait goes on to its end: {on:?}");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_failed_start_is_tried_again_a_second_later() {
    let mut r = rig();
    let f = r.spawn("fussy", 2.0);
    r.play(2.5);
    assert_eq!(r.ints(f, "fussy"), [0], "the failed start is undone");
    let failed = support::problems(&mut r.server).len();
    assert!(
        (1..=4).contains(&failed),
        "tried about once a second, not every tick: {:#?}",
        support::notices(&mut r.server)
    );
    r.spawn("mark", 4.0);
    r.play(1.5);
    assert_eq!(r.ints(f, "fussy"), [1], "tried again, it runs once");
    r.play(2.0);
    assert_eq!(r.ints(f, "fussy"), [1], "and not again");
    r.server.shutdown().unwrap();
}

#[test]
fn a_race_sees_an_event_its_call_waits_for_at_once() {
    let mut r = rig();
    let b = r.spawn("bell", 2.0);
    r.play(5.0);
    let [won, won_at, early_seen] = r.ints(b, "bell")[..] else {
        panic!("the bell's part")
    };
    assert_eq!(won, 1, "the call's arm won, not the 60s arm");
    assert!(
        (20..=22).contains(&won_at),
        "seen within a tick of the event: {won_at}"
    );
    assert_eq!(
        early_seen, 2,
        "an event raised before its wait began is not seen"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn two_arms_on_one_event_are_told_apart_by_the_raiser() {
    let mut r = rig();
    let a = r.spawn("door", 2.0);
    let b = r.spawn("door", 4.0);
    let _listener = r.spawn("listener", 6.0);
    // Arm the second door only: it raises `opened` on its third second.
    support::set_setting(
        &mut r.server,
        b,
        &format!("{MOD}:door--settings"),
        0,
        DynScalar::I64(1),
    );
    r.play(6.0);
    let (ha, hb) = (r.ints(a, "door"), r.ints(b, "door"));
    assert_eq!((ha, hb), (vec![0], vec![1]), "the raiser's arm won");
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The default world's carrier.
fn world_carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<(
                    &manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>,
                    &manifold_engine::InWorldSpace,
                )>()
                .iter()
                .find(|(_, (c, space))| {
                    c.get().0 == manifold_engine::scope_carrier::Scope::World
                        && space.0 == manifold_world::WorldSpaceId::DEFAULT
                })
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default world has a carrier")
}

#[test]
fn a_world_restored_from_a_save_is_never_held() {
    let mut r = rig();
    r.play(2.0);
    let w = world_carrier(&mut r.server);
    let first = r.ints(w, "ticker");
    assert_eq!(first[0], 1, "the world started once: {first:?}");
    assert!(first[1] >= 4, "its timer runs: {first:?}");
    r.no_problems();
    let mut r = r.restart_after(std::time::Duration::from_secs(1));
    let w = world_carrier(&mut r.server);
    let back = r.ints(w, "ticker");
    r.play(1.0);
    let after = r.ints(w, "ticker");
    eprintln!("first {first:?}, back {back:?}, after {after:?}");
    assert_eq!(after[0], 1, "restored, it doesn't start again: {after:?}");
    assert!(
        after[1] >= back[1] + 3,
        "its timer runs at once, not held: {back:?} {after:?}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

/// The console lines the player was sent, each as its debug text.
fn said(player: &Client) -> Vec<String> {
    player.console().iter().map(|c| format!("{c:?}")).collect()
}

/// The world ticker's timer runs (its `every 0.25s`).
fn runs(r: &mut Rig) -> i64 {
    let w = world_carrier(&mut r.server);
    r.ints(w, "ticker")[1]
}

/// `/scripts step [n]` runs n ticks of a held world (one by default) and holds again
/// (decision-proofs r6/proofs-2, Debugging).
#[test]
fn a_held_world_steps_n_ticks_and_holds_again() {
    let mut r = rig();
    r.play(2.0);
    r.player.send_console("/scripts hold");
    r.play(1.0);
    let held = runs(&mut r);
    r.play(3.0);
    assert_eq!(runs(&mut r), held, "held, the timer doesn't run");
    // A quarter second's timer: n ticks of a rate R run it about n / (R / 4) times.
    let quarter = (r.rate() / 4).max(1) as i64;
    let n = 10 * quarter;
    r.player.send_console(&format!("/scripts step {n}"));
    r.play(3.0);
    let stepped = runs(&mut r);
    assert!(
        (9..=11).contains(&(stepped - held)),
        "{n} ticks stepped run the timer about ten times: {held} to {stepped}"
    );
    r.play(3.0);
    assert_eq!(runs(&mut r), stepped, "and the world holds again");
    r.player.send_console("/scripts step");
    r.play(2.0);
    let one = runs(&mut r);
    assert!(
        (0..=1).contains(&(one - stepped)),
        "one tick by default: {stepped} to {one}"
    );
    r.play(2.0);
    assert_eq!(runs(&mut r), one, "held again");
    let lines = said(&r.player);
    assert!(
        lines
            .iter()
            .any(|l| l.contains(&format!("Stepping {n} ticks")))
            && lines.iter().any(|l| l.contains("Stepped 1 tick")),
        "{lines:#?}"
    );
    r.player.send_console("/scripts resume");
    r.play(2.0);
    assert!(runs(&mut r) > one + 4, "resumed, it runs");
    r.server.shutdown().unwrap();
}

/// `/scripts break on` holds the world after a tick in which a run failed
/// (decision-proofs r6/proofs-2, Debugging).
#[test]
fn break_on_holds_after_a_tick_in_which_a_run_failed() {
    let mut r = rig();
    r.play(2.0);
    r.player.send_console("/scripts watch on");
    r.player.send_console("/scripts break on");
    r.play(1.0);
    let before = runs(&mut r);
    r.play(1.0);
    assert!(runs(&mut r) > before, "nothing failed, so it runs");
    // Its start fails while no Mark is in the world.
    r.spawn("fussy", 2.0);
    r.play(2.0);
    let held = runs(&mut r);
    r.play(3.0);
    assert_eq!(runs(&mut r), held, "a run failed, so the world holds");
    let lines = said(&r.player);
    assert!(
        lines.iter().any(|l| l.contains("Break on failure on")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("a run failed")),
        "the watcher is told why it holds: {lines:#?}"
    );
    r.player.send_console("/scripts break off");
    r.player.send_console("/scripts resume");
    r.play(3.0);
    assert!(runs(&mut r) > held, "resumed, with break off, it runs");
    r.server.shutdown().unwrap();
}

/// Outside a development session the hold commands are refused, so players in a
/// normal game are never held (decision-proofs r6/proofs-2, Debugging).
#[test]
fn outside_a_development_session_the_hold_commands_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let booted = ModTest::at(tmp.path().join(MOD))
        .with_dev_mod(tmp.path().join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a session");
    let mut player = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut player], 200).unwrap();
    let rate = support::tick_rate(&mut server);
    let w = world_carrier(&mut server);
    let ticker = |server: &mut Server| {
        let b =
            support::part_or_none(server, w, &format!("{MOD}:ticker--public")).expect("the ticker");
        let mut at = 0;
        let _starts = support::int_at(&b, &mut at);
        support::int_at(&b, &mut at)
    };
    for line in ["/scripts hold", "/scripts step", "/scripts break on"] {
        player.send_console(line);
    }
    server.step_with(&mut [&mut player], rate).unwrap();
    let before = ticker(&mut server);
    server.step_with(&mut [&mut player], 2 * rate).unwrap();
    let after = ticker(&mut server);
    assert!(after >= before + 6, "never held: {before} to {after}");
    let lines = said(&player);
    let refused = lines
        .iter()
        .filter(|l| {
            l.contains("is not a development session")
                || l.contains("needs the `dev.scripts` permission")
        })
        .count();
    assert_eq!(refused, 3, "each is refused in words: {lines:#?}");
    assert!(
        !lines.iter().any(|l| l.contains("Held at tick")),
        "{lines:#?}"
    );
    drop(player);
    server.shutdown().unwrap();
}
