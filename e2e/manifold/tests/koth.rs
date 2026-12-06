//! Rung 4 end to end, in a headless Manifold server: the round-based minigame of
//! `examples/scripts/03-minigame` (king of the hill), unchanged, as the test mod
//! `tests/mods/patina-koth`: a world component on the world's carrier, beside
//! base-teams' Scoreboard and Sides, its hill base-logic's Zone, its titles in
//! base-player's `base:title` style (ladder-on-base 2). It is the `wait` spike
//! (docs/compiler-architecture.md, "`wait`: suspended functions that survive a
//! reload").
//!
//! `the_round_end_to_end`, a development session with two players:
//!
//! 1. The second player's join starts the rounds (`start run_rounds()`): a countdown
//!    (`wait 7s`, then 3, 2, 1 a second apart), a round in which the side on the
//!    hill scores a point a second, and the results (`wait 10s`).
//! 2. A body edit saved mid-wait (the scoring line) reloads live: the paused round
//!    carries on in the new code, from where it waited.
//! 3. An edit that changes what a wait keeps (a new local live across `wait 1s`)
//!    lets the paused round finish on the old code; the next round runs the new.
//! 4. A player leaving cancels the rounds; the world waits for players again.
//!
//! `the_race_and_the_cancel`: `wait first` won by a call that waits and by a time,
//! the loser cancelled with its `defer` run, and a cancelled task's `defer`s run.
//!
//! The costs of resuming and the size of the frames are printed for the report.

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use manifold_ecs::{Entity, VoxelWorld};
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, reload};

const MOD_ID: &str = "patina-koth";
const KOTH: &str = "patina-koth:king_of_the_hill";
const KOTH_PUBLIC: &str = "patina-koth:king_of_the_hill--public";
const KOTH_SETTINGS: &str = "patina-koth:king_of_the_hill--settings";
const SCORE_PUBLIC: &str = "base:scoreboard--public";
const DRILL_PUBLIC: &str = "patina-koth:drill--public";

// `enum Phase { waiting, countdown, playing, results }`
const WAITING: u64 = 0;
const COUNTDOWN: u64 = 1;
const PLAYING: u64 = 2;
const RESULTS: u64 = 3;

fn varint(b: &[u8], at: &mut usize) -> u64 {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let x = b[*at];
        *at += 1;
        v |= u64::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            return v;
        }
    }
}

fn zigzag(u: u64) -> i64 {
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}

/// The save just made reloads on this server, in one tick with the body kept on the
/// hill. How long the engine's watch took to see the save.
fn reloaded(server: &mut Server, clients: &mut [&mut Client]) -> Duration {
    keep(server);
    reload::reloaded_with(server, clients, MOD_ID)
}

fn problems(server: &mut Server) -> Vec<String> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .problems()
                .map(|p| p.notice())
                .collect()
        })
        .unwrap()
}

/// Every player's body, in entity order, with where it stands.
fn bodies(server: &mut Server) -> Vec<(u64, glam::Vec3)> {
    server
        .with_world(|world| {
            let mut out: Vec<(u64, glam::Vec3)> = world
                .hecs_ref()
                .query::<(
                    &manifold_server_state::ControlledBy,
                    &manifold_ecs::Tracked<manifold_player::components::Position>,
                )>()
                .iter()
                .map(|(e, (_, p))| (Entity(e).to_bits(), p.get().0))
                .collect();
            out.sort_by_key(|(e, _)| *e);
            out
        })
        .unwrap()
}

fn spawn(server: &mut Server, archetype: &'static str, at: glam::Vec3) -> u64 {
    server
        .with_world(move |world: &mut VoxelWorld| {
            let templates = Arc::clone(
                &world.resource::<Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates.id(archetype).expect("the archetype");
            let params = manifold_engine::archetype::SpawnParams {
                position: at,
                ..Default::default()
            };
            manifold_engine::archetype::spawn_archetype(world, id, params)
                .expect("it spawns")
                .to_bits()
        })
        .unwrap()
}

fn durable(server: &mut Server, entity: u64) -> u64 {
    server
        .with_world(move |world| {
            manifold_engine::entity_identity::durable_id(world, Entity::from_bits(entity).unwrap())
        })
        .unwrap()
}

/// The entity carrying component `key`'s bytes (the world's carrier, for a world
/// component), and those bytes.
fn carrying(server: &mut Server, key: &'static str) -> Option<(u64, Vec<u8>)> {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if let Some(b) = c.get_bytes(id) {
                    found = Some((Entity(e).to_bits(), b.to_vec()));
                }
            }
            found
        })
        .unwrap()
}

fn bytes_of(server: &mut Server, entity: u64, key: &'static str) -> Vec<u8> {
    server
        .with_world(move |world| {
            world
                .get_component::<manifold_engine::DynComponents>(Entity::from_bits(entity).unwrap())
                .ok()
                .and_then(|c| {
                    c.get_bytes(patina_manifold::decls::type_id(key))
                        .map(<[u8]>::to_vec)
                })
                .unwrap_or_default()
        })
        .unwrap()
}

/// The round's synced state: its phase and the time left.
fn round(server: &mut Server, carrier: u64) -> (u64, f64) {
    let b = bytes_of(server, carrier, KOTH_PUBLIC);
    if b.is_empty() {
        return (WAITING, 0.0);
    }
    let mut at = 0;
    let phase = varint(&b, &mut at);
    let left = f64::from_le_bytes(b[at..at + 8].try_into().unwrap());
    (phase, left)
}

/// The scoreboard: the most points a side has. Only the side on the hill scores in
/// these tests, so it is that side's. base-teams' `points: [Team: int]` is coded as
/// its count, then each team (its lasting id) and its points.
fn score(server: &mut Server, carrier: u64) -> i64 {
    let b = bytes_of(server, carrier, SCORE_PUBLIC);
    if b.is_empty() {
        return 0;
    }
    let mut at = 0;
    let n = varint(&b, &mut at);
    let mut most = 0;
    for _ in 0..n {
        let _team = zigzag(varint(&b, &mut at));
        most = most.max(zigzag(varint(&b, &mut at)));
    }
    most
}

/// A setting of the carrier's round, as an editor sets it.
fn set_setting(
    server: &mut Server,
    entity: u64,
    field: u16,
    value: manifold_engine::dyn_value::DynScalar,
) {
    server
        .with_world(move |world| {
            let id = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(entity).unwrap(),
            );
            // The hill: a placed thing, by the engine's entity reference.
            let value = support::placed_reference(world, KOTH_SETTINGS, field, value);
            let batch = manifold_server_state::settings::SettingsBatch {
                editor: manifold_server_state::settings::Editor::Host,
                edits: vec![manifold_server_state::settings::SettingEdit {
                    entity: id,
                    component: KOTH_SETTINGS.into(),
                    field,
                    change: manifold_server_state::settings::SettingChange::Set(value),
                    expect: None,
                }],
            };
            format!(
                "{:?}",
                manifold_server_state::settings::apply(world, &batch)
            )
        })
        .map(|r| eprintln!("setting {field}: {r}"))
        .unwrap();
}

/// Move an entity to `at`.
fn place(server: &mut Server, entity: u64, at: glam::Vec3) {
    server
        .with_world(move |world| {
            if let Ok(mut p) = world.hecs_ref().get::<&mut manifold_ecs::Tracked<
                manifold_player::components::Position,
            >>(Entity::from_bits(entity).unwrap().0)
            {
                p.get_mut_unattributed().0 = at;
            }
        })
        .unwrap();
}

/// A paused frame: its function, site, layout and locals' size.
type Frame = (u32, u32, u64, usize);

/// The paused calls of the mod: each task's id and frames.
fn tasks(server: &mut Server) -> Vec<(u64, Vec<Frame>)> {
    server
        .with_world(|world| {
            manifold_server_state::guest_tasks::records(world)
                .into_iter()
                .filter(|(_, r)| r.module == MOD_ID)
                .map(|(_, r)| {
                    (
                        r.id,
                        r.stack
                            .iter()
                            .map(|f| (f.function, f.site, f.layout, f.locals.len()))
                            .collect(),
                    )
                })
                .collect()
        })
        .unwrap()
}

thread_local! {
    /// A body to keep standing at a place (the test world has no ground to stand
    /// on): put back there every tick.
    static KEEP: std::cell::Cell<Option<(u64, glam::Vec3)>> = const { std::cell::Cell::new(None) };
}

fn keep(server: &mut Server) {
    if let Some((e, at)) = KEEP.with(|k| k.get()) {
        place(server, e, at);
    }
}

/// Step until `done` holds of the round, at most `max` ticks; the ticks it took.
fn step_until_round(
    server: &mut Server,
    clients: &mut [&mut Client],
    carrier: u64,
    max: u32,
    done: impl Fn((u64, f64), i64) -> bool,
) -> u32 {
    for t in 0..max {
        let (r, s) = (round(server, carrier), score(server, carrier));
        if done(r, s) {
            return t;
        }
        keep(server);
        server.step_with(clients, 1).unwrap();
    }
    panic!(
        "the round never got there: {:?} {:?}; problems {:?}; warnings {:#?}",
        round(server, carrier),
        score(server, carrier),
        problems(server),
        server.warnings()
    );
}

fn titles(c: &Client) -> Vec<String> {
    c.messages()
        .iter()
        .filter(|m| m.style.as_deref() == Some("base:title"))
        .map(|m| m.text.clone())
        .collect()
}

fn boot(tmp: &Path) -> (Session, Server) {
    let dir = tmp.join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    // base-teams' Scoreboard and Sides and base-logic's Zone, with what they need.
    let base = support::base_packs(&["base-teams", "base-logic"]);
    let mut session = Session::open(&dir, &base);
    let koth = session.file("king_of_the_hill.pta");
    let took = session
        .save("king_of_the_hill.pta", &koth)
        .expect("the minigame compiles");
    eprintln!(
        "a full build of patina-koth took {} ms",
        took.took.as_millis()
    );
    let players = tmp.join("patina-e2e-player");
    player_pack(&players, "patina-e2e-player", &[], false);
    support::players_on_base_player(&players);
    // base-player's `base:title` style and its HUD layer, for the titles the round
    // tells the world.
    let mut test = ModTest::at(&dir);
    for d in support::base_packs(&["base-player", "base-teams", "base-logic"]) {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mod boots");
    let server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    (session, server)
}

/// Ticks a second, as the world runs them.
const TPS: u32 = 40;

#[test]
fn the_round_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut session, mut server) = boot(tmp.path());
    let koth = session.file("king_of_the_hill.pta");

    // The world's carrier holds the round from the first ticks [M1].
    let mut carrier = None;
    for _ in 0..20 {
        server.step(1).unwrap();
        if let Some((e, _)) = carrying(&mut server, KOTH) {
            carrier = Some(e);
            break;
        }
    }
    let carrier = carrier.expect("the world carries the round");
    assert_eq!(round(&mut server, carrier), (WAITING, 0.0));
    // A short round for the test: 6 s.
    use manifold_engine::dyn_value::DynScalar;
    set_setting(&mut server, carrier, 2, DynScalar::F64(6.0));
    server.step(2).unwrap();

    // 1. Two players: the second's join starts the rounds.
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if !bodies(&mut server).is_empty() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step_with(&mut [&mut ada], 10).unwrap();
    assert_eq!(
        round(&mut server, carrier).0,
        WAITING,
        "one player waits: {:?}",
        problems(&mut server)
    );
    let mut bo = server.join("bo").expect("bo joins");
    let mut found2 = Vec::new();
    for _ in 0..400 {
        found2 = bodies(&mut server);
        if found2.len() == 2 {
            break;
        }
        server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
    }
    assert_eq!(found2.len(), 2);
    let ticks = step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        30 * TPS,
        |r, _| r.0 == COUNTDOWN,
    );
    // The hill, picked in the "viewport": a marker beside the first player.
    let hill_at = found2[0].1 + glam::Vec3::new(8.0, 0.0, 0.0);
    let hill = spawn(&mut server, "patina-koth:hill", hill_at);
    server.step_with(&mut [&mut ada, &mut bo], 2).unwrap();
    let hill_id = durable(&mut server, hill);
    set_setting(&mut server, carrier, 0, DynScalar::I64(hill_id as i64));
    eprintln!("the countdown began {ticks} ticks after bo's body arrived");
    let t = tasks(&mut server);
    assert_eq!(t.len(), 1, "one task: the rounds: {t:?}");
    eprintln!("counting down, the task's frames: {:?}", t[0].1);
    let wakes = server
        .with_world(|world| {
            manifold_server_state::guest_tasks::records(world)
                .into_iter()
                .map(|(_, r)| format!("{:?} {:?} paused {}", r.wake, r.state, r.paused_at))
                .collect::<Vec<_>>()
        })
        .unwrap();
    eprintln!("wakes {wakes:?} at tick {}", server.tick());
    let counted = step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        12 * TPS,
        |r, _| r.0 == PLAYING,
    );
    eprintln!(
        "the countdown took {counted} ticks ({} s)",
        f64::from(counted) / f64::from(TPS)
    );
    assert!(
        (10 * TPS - 25..=10 * TPS + 25).contains(&counted),
        "7 s then 3, 2, 1: {counted} ticks"
    );
    let told = titles(&ada);
    eprintln!("ada was told: {told:?}");
    // Each title is the mod's message; the countdown's numbers are its arguments,
    // which the harness doesn't record (screens-text-1 ask E7).
    assert!(
        told.len() == 5
            && support::is_text(&told[0], "Round starting!")
            && told[1..4].iter().all(|t| support::is_template(t, &["$n"]))
            && support::is_text(&told[4], "Take the hill!"),
        "the titles, each once, in order: {told:?}"
    );
    assert_eq!(titles(&bo), told, "both players were told the same");

    // One player stands on the hill: their side scores.
    let (on_hill, _) = found2[0];
    KEEP.with(|k| k.set(Some((on_hill, hill_at))));
    place(&mut server, on_hill, hill_at);
    server.step_with(&mut [&mut ada, &mut bo], 10).unwrap();
    let hill_pos = server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(
                    Entity::from_bits(hill).unwrap().0,
                )
                .map(|p| p.get().0)
                .ok()
        })
        .unwrap();
    eprintln!(
        "bodies {:?}; hill {hill_pos:?} want {hill_at:?}",
        bodies(&mut server)
    );
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        4 * TPS,
        |_, s| s >= 1,
    );
    let t = tasks(&mut server);
    eprintln!("playing, the task's frames: {:?}", t[0].1);
    let in_play = t[0].1.clone();

    // Cost of resuming: the task system over a second of play.
    server.start_tick_report().unwrap();
    for _ in 0..TPS {
        keep(&mut server);
        server.step_with(&mut [&mut ada, &mut bo], 1).unwrap();
    }
    let window = server.take_tick_report(40).unwrap();
    eprintln!(
        "tick report: {} ticks, step p50 {:?}",
        window.report.ticks,
        window.report.step_us.as_ref().map(|q| format!("{q:?}"))
    );
    for m in &window.report.mod_budget {
        eprintln!("mod budget: {m:?}");
    }
    for s in &window.report.systems {
        if s.system.contains("koth") || s.system.contains("patina") {
            eprintln!(
                "cost {}: {} runs, {} us total, {} us max",
                s.system, s.runs, s.total_us, s.max_us
            );
        }
    }

    // 2. A body edit mid-wait: the round carries on in the new code [M4].
    let before = score(&mut server, carrier);
    let edited = koth.replace("score.award(1, to: team)", "score.award(2, to: team)");
    assert_ne!(edited, koth);
    let built = session
        .save("king_of_the_hill.pta", &edited)
        .expect("the edit compiles");
    let took = reloaded(&mut server, &mut [&mut ada, &mut bo]);
    eprintln!(
        "the scoring edit built in {} ms and reloaded {} ms after the save",
        built.took.as_millis(),
        took.as_millis()
    );
    let t = tasks(&mut server);
    assert_eq!(t.len(), 1, "the paused round is still there: {t:?}");
    assert_eq!(
        t[0].1.iter().map(|f| (f.0, f.1, f.2)).collect::<Vec<_>>(),
        in_play.iter().map(|f| (f.0, f.1, f.2)).collect::<Vec<_>>(),
        "the same sites and layouts"
    );
    let r0 = score(&mut server, carrier);
    assert_eq!(
        round(&mut server, carrier).0,
        PLAYING,
        "still the same round"
    );
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        2 * TPS,
        |_, s| s > r0,
    );
    let r1 = score(&mut server, carrier);
    eprintln!("the hill's side: {before} before the edit, {r0} at the reload, {r1} a second later");
    assert_eq!(r1 - r0, 2, "the paused round scores in the new code");

    // The round ends on time: the side on the hill leads and wins.
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        30 * TPS,
        |r, _| r.0 == RESULTS,
    );
    server.step_with(&mut [&mut ada, &mut bo], 3).unwrap();
    let told = titles(&ada);
    // Which side won is the message's argument (`sides.name_of(winner)`, a call, so
    // unnamed: `$v1`), which the harness doesn't record (screens-text-1 ask E7).
    assert!(
        told.iter()
            .any(|t| support::is_template(t, &["$v1", " wins!"])),
        "the results: {told:?}"
    );
    let first_round = score(&mut server, carrier);

    // 3. An edit that changes what `wait 1s` keeps, saved during the results: the
    // results finish on whichever code their frames match, and the next round runs
    // the new code (3 a second).
    let reshaped = edited.replace(
        "        while time_left > 0 {",
        "        let bonus = 3\n        while time_left > 0 {",
    );
    let reshaped = reshaped.replace("score.award(2, to: team)", "score.award(bonus, to: team)");
    assert_ne!(reshaped, edited);
    session
        .save("king_of_the_hill.pta", &reshaped)
        .expect("the reshaped round compiles");
    reloaded(&mut server, &mut [&mut ada, &mut bo]);
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        30 * TPS,
        |r, _| r.0 == PLAYING,
    );
    let t = tasks(&mut server);
    eprintln!("the next round, its frames: {:?}", t[0].1);
    // Mid-round, an edit to the layout again: this round keeps its old code.
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        4 * TPS,
        |_, s| s >= 3,
    );
    let a0 = score(&mut server, carrier);
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        2 * TPS,
        |_, s| s > a0,
    );
    let a1 = score(&mut server, carrier);
    assert_eq!(a1 - a0, 3, "the new round scores 3 a second");
    let restored = reshaped.replace(
        "        let bonus = 3\n        while time_left > 0 {",
        "        let bonus = 3\n        let extra = 1\n        while time_left > 0 {",
    );
    let restored = restored.replace(
        "score.award(bonus, to: team)",
        "score.award(bonus + extra, to: team)",
    );
    session
        .save("king_of_the_hill.pta", &restored)
        .expect("the second reshape compiles");
    reloaded(&mut server, &mut [&mut ada, &mut bo]);
    let b0 = score(&mut server, carrier);
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        2 * TPS,
        |_, s| s > b0,
    );
    let b1 = score(&mut server, carrier);
    eprintln!("after a layout edit mid-wait: {b0} then {b1}");
    assert_eq!(
        b1 - b0,
        3,
        "a paused call whose locals changed finishes on the old code"
    );
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        30 * TPS,
        |r, _| r.0 == RESULTS,
    );
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        30 * TPS,
        |r, _| r.0 == PLAYING,
    );
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        4 * TPS,
        |_, s| s >= 4,
    );
    let c0 = score(&mut server, carrier);
    step_until_round(
        &mut server,
        &mut [&mut ada, &mut bo],
        carrier,
        2 * TPS,
        |_, s| s > c0,
    );
    let c1 = score(&mut server, carrier);
    assert_eq!(c1 - c0, 4, "the round after runs the new code");
    eprintln!("the first round's points: {first_round}");

    // 4. Bo leaves: not enough players, the rounds are cancelled.
    bo.leave();
    step_until_round(&mut server, &mut [&mut ada], carrier, 100, |r, _| {
        r.0 == WAITING
    });
    server.step_with(&mut [&mut ada], 2 * TPS).unwrap();
    assert!(
        ada.messages()
            .iter()
            .any(|m| support::is_text(&m.text, "Not enough players. Waiting for more.")),
        "{:?}",
        ada.messages()
    );
    assert!(tasks(&mut server).is_empty(), "the rounds ended");
    assert_eq!(round(&mut server, carrier).0, WAITING);

    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
    drop(ada);
    server.shutdown().unwrap();
}

fn use_entity(server: &mut Server, user: u64, target: u64) {
    server
        .with_world(move |world| {
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(user).unwrap(),
                Entity::from_bits(target).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                None,
                0,
            );
        })
        .unwrap();
}

/// The drill's state: its stage, its cleanups and its presses.
fn drill(server: &mut Server, d: u64) -> (i64, i64, i64) {
    let b = bytes_of(server, d, DRILL_PUBLIC);
    if b.is_empty() {
        return (0, 0, 0);
    }
    let mut at = 0;
    (
        zigzag(varint(&b, &mut at)),
        zigzag(varint(&b, &mut at)),
        zigzag(varint(&b, &mut at)),
    )
}

#[test]
fn the_race_and_the_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let (_session, mut server) = boot(tmp.path());
    let mut ada = server.join("ada").expect("ada joins");
    let mut found = Vec::new();
    for _ in 0..400 {
        found = bodies(&mut server);
        if !found.is_empty() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = found[0].0;
    server.step_with(&mut [&mut ada], 5).unwrap();
    let c = &mut [&mut ada];

    // A race the call wins: the second use returns `hold()` before `patience`.
    let d = spawn(
        &mut server,
        "patina-koth:drill",
        found[0].1 + glam::Vec3::new(1.0, 0.0, 0.0),
    );
    server.step_with(c, 2).unwrap();
    use_entity(&mut server, body, d);
    server.step_with(c, 5).unwrap();
    assert_eq!(
        drill(&mut server, d).0,
        1,
        "racing: {:?}",
        problems(&mut server)
    );
    let t = tasks(&mut server);
    eprintln!("racing, the task's frames: {t:?}");
    use_entity(&mut server, body, d);
    server.step_with(c, 5).unwrap();
    assert_eq!(
        drill(&mut server, d),
        (2, 1, 2),
        "the call won; its defer ran as it returned"
    );
    server.step_with(c, 2 * TPS).unwrap();
    assert_eq!(drill(&mut server, d).0, 5, "the second race");
    // The cost of resuming: the race resumes every tick (`wait until`), a stack of
    // two frames: the race's (its due tick and its call's wake) and the call's.
    let frames = tasks(&mut server);
    eprintln!("the second race's frames: {frames:?}");
    server.start_tick_report().unwrap();
    server.step_with(c, TPS).unwrap();
    let window = server.take_tick_report(40).unwrap();
    for m in &window.report.mod_budget {
        if m.mod_id == MOD_ID {
            eprintln!(
                "resuming every tick: {} resumes, {} us in all ({:.1} us each), at most {} fuel a tick",
                window.report.ticks,
                m.wall_us,
                m.wall_us as f64 / window.report.ticks as f64,
                m.max_fuel
            );
        }
    }
    // The third use cancels the task where it waits: the call it is paused in
    // runs its `defer` [H5].
    use_entity(&mut server, body, d);
    server.step_with(c, 5).unwrap();
    assert_eq!(
        drill(&mut server, d),
        (5, 11, 3),
        "cancelled: hold_again's defer ran"
    );
    assert!(tasks(&mut server).is_empty(), "the cancelled task ended");

    // A race the time wins: `patience` (3 s) before a second use; the losing call
    // is cancelled, so its `defer` runs.
    let e = spawn(
        &mut server,
        "patina-koth:drill",
        found[0].1 + glam::Vec3::new(-1.0, 0.0, 0.0),
    );
    server.step_with(c, 2).unwrap();
    use_entity(&mut server, body, e);
    server.step_with(c, 2 * TPS).unwrap();
    assert_eq!(drill(&mut server, e).0, 1, "still racing after 2 s");
    server.step_with(c, 2 * TPS).unwrap();
    assert_eq!(
        drill(&mut server, e),
        (3, 1, 1),
        "time won; the losing hold cleaned up"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
    drop(ada);
    server.shutdown().unwrap();
}
