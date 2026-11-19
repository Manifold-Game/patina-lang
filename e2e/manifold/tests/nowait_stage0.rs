//! Rung 17, stage 0 (a test-only probe, retired at the rung's end): the countdown of
//! `examples/scripts/03-minigame/nowait.pta`, run in a headless server beside the
//! `wait` countdown it is shown to compare with.
//!
//! `after(d, then: f)` does not exist yet, so each one is written by hand as what a
//! lowering through `start` would make: `start` of a function that waits `d`, then
//! calls `f`. The chain is put in the minigame's component in place of `count_down`,
//! as the excerpt reads (its `phase` and `play_round` are the component's), with the
//! rest of `tests/mods/patina-koth` unchanged. Printed for the spec: each title with
//! the tick it reached a player, counted from "Round starting!"; the mod's tasks; the
//! component's bytes. (The cost print finds no system named for the mod in the tick
//! report at engine `b4f4b39ff4`, so it prints nothing.)

mod support;

use std::path::Path;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, notices, player_pack, repo, tasks, tick_rate};

const MOD_ID: &str = "patina-koth";
const KOTH: &str = "patina-koth:king_of_the_hill";

/// `nowait.pta`'s four functions, each `after(d, then: f)` as `start` of a function
/// that waits `d` and calls `f`.
const CHAIN: &str = "    fn count_down() {
        phase = .countdown
        world.tell(\"Round starting!\", as: .title)
        start after_say_three()
    }

    fn say_three() {
        world.tell(\"3\", as: .title)
        start after_say_two()
    }

    fn say_two() {
        world.tell(\"2\", as: .title)
        start after_say_one()
    }

    fn say_one() {
        world.tell(\"1\", as: .title)
        start after_play_round()
    }

    fn after_say_three() {
        wait 7s
        say_three()
    }

    fn after_say_two() {
        wait 1s
        say_two()
    }

    fn after_say_one() {
        wait 1s
        say_one()
    }

    fn after_play_round() {
        wait 1s
        play_round()
    }

";

fn with_chain(koth: &str) -> String {
    let from = koth.find("    fn count_down() {").expect("count_down");
    let to = koth.find("    fn play_round() {").expect("play_round");
    format!("{}{CHAIN}{}", &koth[..from], &koth[to..])
}

fn titles(c: &Client) -> Vec<String> {
    c.messages()
        .iter()
        .filter(|m| m.style.as_deref() == Some("base:title"))
        .map(|m| m.text.clone())
        .collect()
}

fn carrier(server: &mut Server) -> u64 {
    let id = patina_manifold::decls::type_id(KOTH);
    for _ in 0..40 {
        server.step(1).unwrap();
        let found = server
            .with_world(move |world| {
                world
                    .hecs_ref()
                    .query::<&manifold_engine::DynComponents>()
                    .iter()
                    .find(|(_, c)| c.get_bytes(id).is_some())
                    .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
            })
            .unwrap();
        if let Some(e) = found {
            return e;
        }
    }
    panic!("the world carries the round");
}

/// Boot the mod with `src` as its minigame, join two players, and watch twelve
/// seconds from the second one's join.
fn run(tmp: &Path, label: &str, chain: bool) {
    let dir = tmp.join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let mut session = Session::open(&dir, &[]);
    let koth = session.file("king_of_the_hill.pta");
    let src = if chain { with_chain(&koth) } else { koth };
    let built = session
        .save("king_of_the_hill.pta", &src)
        .unwrap_or_else(|e| panic!("{label} compiles: {e:#?}"));
    eprintln!(
        "[{label}] component {} B, built in {} ms",
        built.size,
        built.took.as_millis()
    );
    let players = tmp.join("patina-e2e-player");
    player_pack(&players, "patina-e2e-player", &[], false);
    let booted = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let tps = tick_rate(&mut server);
    let carrier = carrier(&mut server);

    // The hill, set before the round so `play_round` has one to read.
    let hill = support::spawn(
        &mut server,
        "patina-koth:hill",
        glam::Vec3::new(8.0, 0.0, 0.0),
    );
    server.step(2).unwrap();
    let hill_id = support::durable(&mut server, hill);
    support::set_setting(
        &mut server,
        carrier,
        "patina-koth:king_of_the_hill--settings",
        0,
        manifold_engine::dyn_value::DynScalar::I64(hill_id as i64),
    );

    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 20).unwrap();
    let mut bo = server.join("bo").expect("bo joins");
    let joined = server.tick();
    server.start_tick_report().unwrap();

    let mut seen = 0;
    let mut start: Option<u64> = None;
    let mut told: Vec<(i64, String)> = Vec::new();
    let mut most = 0;
    let mut alive: Vec<(i64, usize)> = Vec::new();
    for _ in 0..(13 * tps) {
        server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
        let now = server.tick();
        let all = titles(&ada);
        for t in &all[seen..] {
            if start.is_none() && t == "Round starting!" {
                start = Some(now);
            }
            let from = start.map_or(-1, |s| (now - s) as i64);
            told.push((from, t.clone()));
        }
        seen = all.len();
        let n = tasks(&mut server, MOD_ID).len();
        if alive.last().map(|(_, k)| *k) != Some(n) {
            alive.push((start.map_or(-1, |s| (now - s) as i64), n));
        }
        most = most.max(n);
        if start.is_some_and(|s| now - s == u64::from(3 * tps)) {
            for (owner, r) in tasks(&mut server, MOD_ID) {
                eprintln!(
                    "[{label}] at 3 s: task {} of {owner}, wake {:?}, frames {:?}",
                    r.id,
                    r.wake,
                    r.stack
                        .iter()
                        .map(|f| (f.function, f.site, f.layout, f.locals.len()))
                        .collect::<Vec<_>>()
                );
            }
        }
    }
    let window = server.take_tick_report(40).unwrap();
    eprintln!(
        "[{label}] {tps} ticks a second; the countdown began {} ticks after bo joined",
        start.map_or(-1, |s| (s - joined) as i64)
    );
    eprintln!("[{label}] titles (tick from \"Round starting!\", text): {told:?}");
    eprintln!("[{label}] tasks alive (from tick, count): {alive:?}; at most {most}");
    for s in &window.report.systems {
        if s.system.contains("koth") || s.system.contains("patina") {
            eprintln!(
                "[{label}] cost {}: {} runs, {} us total, {} us max over {} ticks",
                s.system, s.runs, s.total_us, s.max_us, window.report.ticks
            );
        }
    }
    eprintln!("[{label}] problems {:?}", notices(&mut server));
    assert_eq!(titles(&bo), titles(&ada), "both players were told the same");
}

#[test]
fn the_countdown_with_and_without_wait() {
    let tmp = tempfile::tempdir().unwrap();
    run(&tmp.path().join("wait"), "wait", false);
    run(&tmp.path().join("chain"), "chain", true);
}
