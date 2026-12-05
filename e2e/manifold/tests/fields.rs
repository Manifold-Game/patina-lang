//! Rung 5 end to end, in a headless Manifold server: reloads that change a
//! component's fields, on the round-based minigame (`tests/mods/patina-koth`,
//! unchanged on disk; each test edits its own copy, as a creator saves in the
//! studio). It is the "reloads that change fields" spike
//! (docs/compiler-architecture.md) and finishes the `wait` story of rung 4:
//!
//! - `a_synced_var_added_mid_round`: a new `sync var` reaches the live round at its
//!   starting value, the paused round carries on in the new code, and the client is
//!   told and sent the new layout without leaving.
//! - `a_var_renamed_with_was`: `sync var seconds_left = 0s was time_left` keeps the
//!   value on the live copy.
//! - `an_enum_case_renamed_with_was`: `enum Phase { …, live was playing }`, moved
//!   last, keeps the live round's phase (O5's `variants_were`).
//! - `an_enum_case_removed_is_carried_by_the_upgrade` (O5, the engine's E2): `playing`
//!   removed mid-round, the upgrade reads the case the release saved and sets `live`.
//! - `a_var_moved_to_another_part_is_carried_by_the_upgrade` (O5, the engine's E1): a
//!   drill's `presses` moved from its synced part to its server part, carried over by
//!   an upgrade that reads the part that saved it.
//! - `a_type_changed_with_an_upgrade`: `time_left` becomes whole seconds, and
//!   `upgrade(old)` carries the value over (`round(t / 1s)`).
//! - `fields_and_a_wait_changed_together`: one edit changes the round's fields and
//!   what `play_round`'s `wait 1s` keeps; the engine drops the paused round
//!   (`tasks.take-lost`), and the new `on load` restarts the rounds.
//! - `a_first_synced_var_is_added_live`: a first synced var on the test-only
//!   `Referee` adds a part; the engine's development reload adds it to the running
//!   world (`reload_adds_components`), the compiler says nothing, and the round
//!   carries on.
//! - `a_setting_renamed_with_was_keeps_a_placed_things_value` (A1): a setting an
//!   editor set, saved, renamed with `was` while the game is off, loads its value.
//! - `field_changes_across_a_save_and_a_restart`: save, quit, rename and change a
//!   type, load: the saved copy upgrades and the paused round carries on; then a
//!   second restart whose edit moves a wait loses the round, and `on load`
//!   restarts it.
//! - `the_cost_of_a_field_change`: the reload tick with a field change against one
//!   with a body change, over 2,000 entities with the changed component.

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use manifold_ecs::{Entity, VoxelWorld};
use manifold_engine::dyn_value::DynScalar;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Saved, Session, copy_sources, player_pack, reload};

const MOD_ID: &str = "patina-koth";
const KOTH: &str = "patina-koth:king_of_the_hill";
const KOTH_PUBLIC: &str = "patina-koth:king_of_the_hill--public";
const KOTH_SETTINGS: &str = "patina-koth:king_of_the_hill--settings";
const SCORE_PUBLIC: &str = "base:scoreboard--public";
const DRILL_PUBLIC: &str = "patina-koth:drill--public";
const REFEREE_PUBLIC: &str = "patina-koth:referee--public";

// `enum Phase { waiting, countdown, playing, results }`
const COUNTDOWN: u64 = 1;
const PLAYING: u64 = 2;

/// Ticks a second, as the world runs them.
const TPS: u32 = 40;

/// `on load`, as the decisions write it (M4): restart the rounds where they were.
const ON_LOAD: &str = "    on load {
        if phase != .waiting { rounds = start run_rounds() }
    }

    on player_left(player: Player) {";

/// Rename a var the round's HUD shows, in the HUD's file: the build checks every
/// binding against the scripts, so a rename is saved in both.
fn rename_on_the_hud(session: &Session, from: &str, to: &str) {
    let hud = session.dir.join("assets/ui/hud/round.ui.ron");
    let text = std::fs::read_to_string(&hud).unwrap();
    let (from, to) = (
        format!("king_of_the_hill.{from}\""),
        format!("king_of_the_hill.{to}\""),
    );
    assert!(text.contains(&from), "the HUD shows it");
    std::fs::write(&hud, text.replace(&from, &to)).unwrap();
}

/// Edit `scripts/king_of_the_hill.pta` and save it.
fn edit_koth(session: &mut Session, f: impl Fn(String) -> String) -> Saved {
    let before = session.file("king_of_the_hill.pta");
    let after = f(before.clone());
    assert_ne!(after, before, "the edit changes the file");
    session
        .save("king_of_the_hill.pta", &after)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"))
}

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

fn f64_at(b: &[u8], at: &mut usize) -> f64 {
    let v = f64::from_le_bytes(b[*at..*at + 8].try_into().unwrap());
    *at += 8;
    v
}

/// The save just made reloads on this server, in one tick with the body kept on the
/// hill. How long the engine's watch took to see the save.
fn reloaded(server: &mut Server, ada: &mut Client) -> Duration {
    keep(server);
    reload::reloaded_with(server, &mut [ada], MOD_ID)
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

fn carrying(server: &mut Server, key: &'static str) -> Option<u64> {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(Entity(e).to_bits());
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

/// The round's phase and its time left, while `time_left` is a time and the
/// part's first two fields (as in the minigame unchanged).
fn round(server: &mut Server, carrier: u64) -> (u64, f64) {
    let b = bytes_of(server, carrier, KOTH_PUBLIC);
    if b.is_empty() {
        return (0, 0.0);
    }
    let mut at = 0;
    let phase = varint(&b, &mut at);
    let left = f64_at(&b, &mut at);
    (phase, left)
}

fn phase(server: &mut Server, carrier: u64) -> u64 {
    let b = bytes_of(server, carrier, KOTH_PUBLIC);
    if b.is_empty() {
        return 0;
    }
    varint(&b, &mut 0)
}

/// The scoreboard: the most points a side has, the side on the hill's (one player
/// plays here). base-teams' `points: [Team: int]` is coded as its count, then each
/// team (its lasting id) and its points.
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

fn set_setting(server: &mut Server, entity: u64, field: u16, value: DynScalar) {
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

/// A paused frame: its function, site and layout.
type Frame = (u32, u32, u64);

/// The mod's paused calls: each task's id and frames.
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
                            .map(|f| (f.function, f.site, f.layout))
                            .collect(),
                    )
                })
                .collect()
        })
        .unwrap()
}

thread_local! {
    /// A body kept standing on the hill (the test world has no ground).
    static KEEP: std::cell::Cell<Option<(u64, glam::Vec3)>> = const { std::cell::Cell::new(None) };
}

fn keep(server: &mut Server) {
    if let Some((e, at)) = KEEP.with(|k| k.get()) {
        place(server, e, at);
    }
}

fn step(server: &mut Server, client: &mut Client, ticks: u32) {
    for _ in 0..ticks {
        keep(server);
        server.step_with(&mut [client], 1).unwrap();
    }
}

/// Step until `done` holds, at most `max` ticks; the ticks it took.
fn step_until(
    server: &mut Server,
    client: &mut Client,
    max: u32,
    what: &str,
    done: impl Fn(&mut Server) -> bool,
) -> u32 {
    for t in 0..max {
        if done(server) {
            return t;
        }
        keep(server);
        server.step_with(&mut [client], 1).unwrap();
    }
    panic!(
        "never got to {what}; problems {:?}; warnings {:#?}",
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

/// A running round: the session, the server, one player on the hill.
struct Round {
    session: Session,
    server: Server,
    ada: Client,
    carrier: u64,
}

fn boot_server(dir: &Path, tmp: &Path, saves: Option<&Path>) -> Server {
    let players = tmp.join("patina-e2e-player");
    if !players.exists() {
        player_pack(&players, "patina-e2e-player", &[], false);
        support::players_on_base_player(&players);
    }
    // base-player's `base:title` style and its HUD layer, for the titles the round
    // tells the world.
    let mut test = ModTest::at(dir);
    for d in support::base_packs(&["base-player", "base-teams", "base-logic"]) {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mod boots");
    let mut options = ServeOptions::default().development();
    if let Some(s) = saves {
        options = options.saves_in(s);
    }
    booted.serve_with(options).expect("a development session")
}

/// What the minigame is built with: base-teams' Scoreboard and Sides and base-logic's
/// Zone, with what they need.
fn base() -> Vec<std::path::PathBuf> {
    support::base_packs(&["base-teams", "base-logic"])
}

/// Join `name`, wait for their body, and keep it on the hill at `hill_at` (if
/// any). Gives the body.
fn join(server: &mut Server, name: &str, hill_at: Option<glam::Vec3>) -> (Client, u64) {
    let mut client = server.join(name).expect("the player joins");
    let mut found = Vec::new();
    for _ in 0..400 {
        found = bodies(server);
        if !found.is_empty() {
            break;
        }
        server.step_with(&mut [&mut client], 1).unwrap();
    }
    let body = found.first().expect("a body").0;
    if let Some(at) = hill_at {
        KEEP.with(|k| k.set(Some((body, at))));
        place(server, body, at);
    }
    (client, body)
}

/// Boot the minigame with one player and play into a round, scoring on the
/// hill: a 30 s round, a one-player game (two settings, as an editor sets them).
fn start(tmp: &Path, saves: Option<&Path>, edit: impl Fn(String) -> String) -> Round {
    KEEP.with(|k| k.set(None));
    let dir = tmp.join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let mut session = Session::open(&dir, &base());
    let koth = edit(session.file("king_of_the_hill.pta"));
    session
        .save("king_of_the_hill.pta", &koth)
        .expect("the minigame compiles");
    let mut server = boot_server(&dir, tmp, saves);
    let mut carrier = None;
    for _ in 0..20 {
        server.step(1).unwrap();
        if let Some(e) = carrying(&mut server, KOTH) {
            carrier = Some(e);
            break;
        }
    }
    let carrier = carrier.expect("the world carries the round");
    set_setting(&mut server, carrier, 1, DynScalar::I64(1));
    set_setting(&mut server, carrier, 2, DynScalar::F64(30.0));
    server.step(2).unwrap();
    let (mut ada, body) = join(&mut server, "ada", None);
    let at = bodies(&mut server)
        .into_iter()
        .find(|(e, _)| *e == body)
        .unwrap()
        .1;
    let hill_at = at + glam::Vec3::new(8.0, 0.0, 0.0);
    let hill = spawn(&mut server, "patina-koth:hill", hill_at);
    step(&mut server, &mut ada, 2);
    let hill_id = durable(&mut server, hill);
    set_setting(&mut server, carrier, 0, DynScalar::I64(hill_id as i64));
    KEEP.with(|k| k.set(Some((body, hill_at))));
    step_until(&mut server, &mut ada, 15 * TPS, "the round", |s| {
        phase(s, carrier) == PLAYING
    });
    step_until(&mut server, &mut ada, 4 * TPS, "a point", |s| {
        score(s, carrier) >= 2
    });
    Round {
        session,
        server,
        ada,
        carrier,
    }
}

#[test]
fn a_synced_var_added_mid_round() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    assert_eq!(before.len(), 1, "the rounds: {before:?}");
    let (_, left0) = round(&mut server, carrier);
    let handle = server
        .component_handle(KOTH_PUBLIC)
        .unwrap()
        .expect("the part replicates");
    let sent0 = ada.component_values(handle);
    eprintln!("the client's copy before: {sent0:?}");

    // Add a synced var mid-round: the round number, counted at each countdown.
    let saved = edit_koth(&mut session, |s| {
        s.replace(
            "    sync var time_left = 0s\n",
            "    sync var time_left = 0s\n    sync var round = 0\n",
        )
        .replace(
            "        phase = .countdown\n",
            "        phase = .countdown\n        round += 1\n",
        )
    });
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    let took = reloaded(&mut server, &mut ada);
    eprintln!(
        "built in {} ms; the engine's watch saw the save {} ms after it",
        saved.took.as_millis(),
        took.as_millis()
    );

    // The live round has the new var at its starting value, its time kept.
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 0;
    let (ph, left, rnd) = (
        varint(&b, &mut at),
        f64_at(&b, &mut at),
        zigzag(varint(&b, &mut at)),
    );
    eprintln!("after the reload: phase {ph}, time left {left}, round {rnd} (left {left0} before)");
    assert_eq!(ph, PLAYING);
    assert_eq!(rnd, 0, "the new var starts at its starting value");
    assert!(
        left > 0.0 && (left == left0 || left == left0 - 1.0),
        "the time is kept: one tick passed, so it is what it was or a second less ({left0} then {left})"
    );
    let after = tasks(&mut server);
    assert_eq!(
        after, before,
        "the paused round carries on: same task, same frames"
    );

    // The client was told, and is sent the new layout without leaving.
    let told = reload::frame(&mut server, &mut ada, MOD_ID, 1, keep);
    assert_eq!(told.generation, 1, "the mod's first reload");
    assert!(!told.components.is_empty(), "with the changed layout");
    assert_eq!(
        reload::history(&mut server),
        [(MOD_ID.to_string(), 1, told.components.clone())],
        "one reload changed a layout on this server, and the client was sent that change"
    );
    step(&mut server, &mut ada, 3);
    let sent = ada.component_values(handle);
    eprintln!("the client's copy after: {sent:?}");
    let bytes = &sent.first().expect("the client holds the round").1;
    assert_eq!(bytes.len(), 1 + 8 + 1, "phase, time left and the new round");

    // The round plays on in the new code; the next countdown counts round 1.
    step_until(&mut server, &mut ada, 40 * TPS, "the next countdown", |s| {
        phase(s, carrier) == COUNTDOWN
    });
    step(&mut server, &mut ada, 3);
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 0;
    varint(&b, &mut at);
    f64_at(&b, &mut at);
    assert_eq!(zigzag(varint(&b, &mut at)), 1, "the next round is round 1");
    let sent = ada.component_values(handle);
    let mut at = 9;
    assert_eq!(
        zigzag(varint(&sent[0].1, &mut at)),
        1,
        "and the client sees it"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

#[test]
fn a_var_renamed_with_was() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    let (_, left0) = round(&mut server, carrier);
    assert!(left0 > 0.0, "a round is running: {left0}");
    rename_on_the_hud(&session, "time_left", "seconds_left");
    let saved = edit_koth(&mut session, |s| renamed(s, " was time_left"));
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    reloaded(&mut server, &mut ada);
    // The renamed var is declared above `phase` now, so the part's bytes are in a
    // new order: read where the new code keeps it, the value is the old one. (Read
    // as the old layout, these bytes are no phase and no time.)
    let (left, ph) = renamed_round(&mut server, carrier);
    eprintln!("time_left {left0} before, seconds_left {left} after");
    assert_eq!(ph, PLAYING);
    assert!(
        left > 0.0 && (left == left0 || left == left0 - 1.0),
        "the value carries over under its new name ({left0} then {left})"
    );
    assert_eq!(tasks(&mut server), before, "the paused round carries on");
    let l1 = renamed_round(&mut server, carrier).0;
    step(&mut server, &mut ada, 2 * TPS);
    let l2 = renamed_round(&mut server, carrier).0;
    assert!(
        l1 - l2 >= 1.0,
        "the new code counts it down: {l1} then {l2}"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// `time_left` renamed `seconds_left` and declared above `phase` (so the part's bytes
/// change order); `was` is ` was time_left`, or nothing for a rename that says
/// nothing of the old name.
fn renamed(s: String, was: &str) -> String {
    s.replace("    sync var time_left = 0s\n", "")
        .replace(
            "    sync var phase = Phase.waiting\n",
            &format!("    sync var seconds_left = 0s{was}\n    sync var phase = Phase.waiting\n"),
        )
        .replace("time_left = round_length", "seconds_left = round_length")
        .replace("while time_left > 0", "while seconds_left > 0")
        .replace("time_left -= 1s", "seconds_left -= 1s")
}

/// The round after [`renamed`]: `seconds_left`, then the phase.
fn renamed_round(server: &mut Server, carrier: u64) -> (f64, u64) {
    let b = bytes_of(server, carrier, KOTH_PUBLIC);
    assert_eq!(b.len(), 8 + 1, "a time, then the phase: {b:?}");
    let mut at = 0;
    let left = f64_at(&b, &mut at);
    (left, varint(&b, &mut at))
}

/// O5: a case renamed with `was` mid-round, and moved last, so its index changes too.
/// The part declares `variants_were` (`phase`, `playing`, `live`), the engine reads
/// the saved `playing` as `live` (by name, not index), and the round plays on.
#[test]
fn an_enum_case_renamed_with_was() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    let (ph, left0) = round(&mut server, carrier);
    assert_eq!(ph, PLAYING);
    let saved = edit_koth(&mut session, |s| {
        s.replace(
            "enum Phase { waiting, countdown, playing, results }",
            "enum Phase { waiting, countdown, results, live was playing }",
        )
        .replace("            .playing   =>", "            .live      =>")
        .replace("phase = .playing", "phase = .live")
    });
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    reloaded(&mut server, &mut ada);
    // `live` is the fourth case; `playing` was the third.
    const LIVE: u64 = 3;
    let (ph, left) = round(&mut server, carrier);
    assert_eq!(ph, LIVE, "the saved `playing` is `live`");
    assert!(left == left0 || left == left0 - 1.0, "{left0} then {left}");
    assert_eq!(tasks(&mut server), before, "the paused round carries on");
    step(&mut server, &mut ada, 2 * TPS);
    let (ph, left2) = round(&mut server, carrier);
    assert_eq!(ph, LIVE);
    assert!(left - left2 >= 1.0, "it counts down: {left} then {left2}");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// O5 (versioning-2, the engine's E2): `playing` removed mid-round, with no `was`. The
/// engine can't carry a saved `playing` by name; the upgrade reads it as the case the
/// release saved (`old.phase`, the enum as it was) and sets `live`, moved last so only
/// the upgrade can have put it there.
#[test]
fn an_enum_case_removed_is_carried_by_the_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    let (ph, left0) = round(&mut server, carrier);
    assert_eq!(ph, PLAYING);
    let saved = edit_koth(&mut session, |s| {
        s.replace(
            "enum Phase { waiting, countdown, playing, results }",
            "enum Phase { waiting, countdown, results, live }",
        )
        .replace("            .playing   =>", "            .live      =>")
        .replace("phase = .playing", "phase = .live")
        .replace(
            "    on player_left(player: Player) {",
            "    upgrade(old) {\n        if let p = old.phase {\n            if p == .playing { phase = .live }\n        }\n    }\n\n    on player_left(player: Player) {",
        )
    });
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    reloaded(&mut server, &mut ada);
    const LIVE: u64 = 3;
    let (ph, left) = round(&mut server, carrier);
    assert_eq!(ph, LIVE, "the upgrade made the saved `playing` `live`");
    assert!(left == left0 || left == left0 - 1.0, "{left0} then {left}");
    assert_eq!(tasks(&mut server), before, "the paused round carries on");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// O5 (versioning-2, the engine's E1): a drill's `presses`, saved in its synced part,
/// moved to its server part. The engine upgrades the server part with every part the
/// copy saved, so the upgrade reads `old.presses` from the synced part and sets it.
#[test]
fn a_var_moved_to_another_part_is_carried_by_the_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let mut session = Session::open(&dir, &base());
    let koth = session.file("king_of_the_hill.pta");
    session.save("king_of_the_hill.pta", &koth).unwrap();
    let mut server = boot_server(&dir, tmp.path(), None);
    server.step(5).unwrap();
    let (mut ada, body) = join(&mut server, "ada", None);
    let at = support::position(&mut server, body);
    let drill = spawn(&mut server, "patina-koth:drill", at);
    step(&mut server, &mut ada, 2);
    support::use_entity(&mut server, body, drill);
    step(&mut server, &mut ada, 4);
    let public = support::ints(&support::part(&mut server, drill, DRILL_PUBLIC));
    assert_eq!(public[2], 1, "one press, in the synced part: {public:?}");
    let src = session.file("drill.pta");
    let moved = src
        .replacen("    sync var presses = 0\n", "", 1)
        .replacen(
            "    var running: Task? = none\n",
            "    var running: Task? = none\n    var presses = 0\n\n    upgrade(old) {\n        if let p = old.presses { presses = p }\n    }\n",
            1,
        );
    assert_ne!(moved, src);
    let saved = session
        .save("drill.pta", &moved)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    assert!(
        saved.warnings.is_empty(),
        "carried by the upgrade, so nothing starts again: {:?}",
        saved.warnings
    );
    reloaded(&mut server, &mut ada);
    // The server part: `running`, then `presses`.
    let own = support::ints(&support::part(&mut server, drill, "patina-koth:drill"));
    assert_eq!(
        own.get(1),
        Some(&1),
        "the press came over from the synced part: {own:?}"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// The control for `a_var_renamed_with_was`: the same edit without `was`. The build
/// says the old var's value is lost, and the live copy starts again at 0.
#[test]
fn a_var_renamed_without_was_starts_again() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let (_, left0) = round(&mut server, carrier);
    assert!(left0 > 1.0, "a round is running: {left0}");
    rename_on_the_hud(&session, "time_left", "seconds_left");
    let saved = edit_koth(&mut session, |s| renamed(s, ""));
    eprintln!("the build: {:#?}", saved.warnings);
    assert_eq!(
        saved.warnings,
        [
            "scripts/king_of_the_hill.pta:6:11 P0972 every copy of `KingOfTheHill` loses `time_left`: no var has its name any more"
        ],
        "the build says `time_left`'s value goes"
    );
    reloaded(&mut server, &mut ada);
    let (left, _) = renamed_round(&mut server, carrier);
    assert!(
        left <= 0.0,
        "without `was` the new var starts again: {left0} s were left, now {left}"
    );
}

/// R1: an enum gains a case mid-round. The part's persist version rises with its
/// declared kinds (the ledger on disk says so), the engine takes the save, and the
/// world saved under the new version opens again. Before the fix the version stayed
/// and the engine refused both.
#[test]
fn an_enum_case_added_mid_round_and_across_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), Some(&saves), |s| s);
    let before = tasks(&mut server);
    let (_, left0) = round(&mut server, carrier);
    let ledger = |session: &Session| {
        std::fs::read_to_string(session.dir.join(".patina/shapes.txt"))
            .unwrap()
            .lines()
            .filter(|l| l.starts_with("king_of_the_hill--public "))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let rows = ledger(&session);
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert!(
        rows[0].starts_with("king_of_the_hill--public 1 "),
        "{rows:#?}"
    );

    let saved = edit_koth(&mut session, |s| {
        s.replace(
            "enum Phase { waiting, countdown, playing, results }",
            "enum Phase { waiting, countdown, playing, results, overtime }",
        )
        .replace(
            "            .results   => player.tell(\"The next round starts soon.\")
",
            "            .results   => player.tell(\"The next round starts soon.\")
            .overtime  => player.tell(\"Overtime.\")
",
        )
    });
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    // A development save: a draft of version 2, which the ledger doesn't record (D09).
    let rows = ledger(&session);
    assert_eq!(rows.len(), 1, "the release alone: {rows:#?}");
    let shape =
        patina_db::ReloadShape::from_component(&std::fs::read(session.component()).unwrap())
            .expect("the component carries its shape");
    let part = &shape.parts["king_of_the_hill--public"];
    assert_eq!((part.version, part.draft), (Some(2), true));
    assert!(
        part.fields
            .iter()
            .any(|f| f.kind.as_deref() == Some("Enum(waiting|countdown|playing|results|overtime)")),
        "the draft holds the five cases: {:#?}",
        part.fields
    );
    reloaded(&mut server, &mut ada);
    let (ph, left) = round(&mut server, carrier);
    assert_eq!(ph, PLAYING, "the round plays on");
    assert!(left == left0 || left == left0 - 1.0, "{left0} then {left}");
    assert_eq!(tasks(&mut server), before, "the paused round carries on");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
    let red = score(&mut server, carrier);
    ada.leave();
    server.shutdown().expect("a clean shutdown saves the world");

    // The world saved under version 2 opens, and the round carries on.
    let mut server = boot_server(&session.dir, tmp.path(), Some(&saves));
    server.step(2).unwrap();
    let carrier = carrying(&mut server, KOTH).expect("the saved world's carrier");
    let (ph, left1) = round(&mut server, carrier);
    assert_eq!(ph, PLAYING, "the saved round");
    assert!(left1 > 0.0 && left1 <= left, "{left} saved, {left1} loaded");
    assert_eq!(score(&mut server, carrier), red, "the scoreboard as saved");
    assert_eq!(tasks(&mut server), before, "the paused round was saved");
    let (mut ada, _) = join(&mut server, "ada", KEEP.with(|k| k.get()).map(|(_, at)| at));
    step(&mut server, &mut ada, 2 * TPS);
    let (ph, left2) = round(&mut server, carrier);
    assert_eq!(ph, PLAYING);
    assert!(left1 - left2 >= 1.0, "it counts down: {left1} then {left2}");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// `time_left` as whole seconds: the edit and its upgrade.
fn whole_seconds(s: String) -> String {
    s.replace(
        "    sync var time_left = 0s\n",
        "    sync var time_left = 0\n",
    )
    .replace(
        "time_left = round_length",
        "time_left = round(round_length / 1s)",
    )
    .replace("time_left -= 1s", "time_left -= 1")
    .replace(
        "    on player_left(player: Player) {",
        "    upgrade(old) {
        if let t = old.time_left { time_left = round(t / 1s) }
    }

    on player_left(player: Player) {",
    )
}

#[test]
fn a_type_changed_with_an_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    let (_, left0) = round(&mut server, carrier);
    let saved = edit_koth(&mut session, whole_seconds);
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    reloaded(&mut server, &mut ada);
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 0;
    let ph = varint(&b, &mut at);
    let left = zigzag(varint(&b, &mut at));
    assert_eq!(at, b.len(), "the part is phase and an int now");
    eprintln!("time_left: {left0} s (a time) before, {left} (an int) after");
    assert_eq!(ph, PLAYING);
    assert!(
        left > 0 && (left == left0 as i64 || left == left0 as i64 - 1),
        "the upgrade carried the value over ({left0} then {left})"
    );
    assert_eq!(tasks(&mut server), before, "the paused round carries on");
    step(&mut server, &mut ada, 2 * TPS);
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 1;
    let later = zigzag(varint(&b, &mut at));
    assert!(
        left - later >= 1,
        "the new code counts whole seconds: {left} then {later}"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

#[test]
fn fields_and_a_wait_changed_together() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    assert_eq!(before.len(), 1);
    let starts = titles(&ada)
        .iter()
        .filter(|t| support::is_text(t, "Round starting!"))
        .count();
    // One save: a new synced var (the fields change), a local `wait 1s` keeps (the
    // wait changes), and `on load` to restart what is lost.
    let saved = edit_koth(&mut session, |s| {
        s.replace(
            "    sync var time_left = 0s\n",
            "    sync var time_left = 0s\n    sync var round = 0\n",
        )
        .replace(
            "        while time_left > 0 {",
            "        let bonus = 2\n        while time_left > 0 {",
        )
        .replace("score.award(1, to: team)", "score.award(bonus, to: team)")
        .replace("    on player_left(player: Player) {", ON_LOAD)
    });
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    reloaded(&mut server, &mut ada);
    // The old code ran over the round's old layout, so it is unloaded at once and
    // the paused round is lost; `on load` starts the rounds again.
    step_until(&mut server, &mut ada, 2 * TPS, "the countdown again", |s| {
        phase(s, carrier) == COUNTDOWN
    });
    let after = tasks(&mut server);
    assert_eq!(after.len(), 1, "one round again: {after:?}");
    assert_ne!(after[0].0, before[0].0, "a new task");
    step(&mut server, &mut ada, 2);
    let again = titles(&ada)
        .iter()
        .filter(|t| support::is_text(t, "Round starting!"))
        .count();
    assert_eq!(
        again,
        starts + 1,
        "the countdown began again: {:?}",
        titles(&ada)
    );
    // The restarted round runs the new code: 2 points a second.
    step_until(&mut server, &mut ada, 12 * TPS, "the round", |s| {
        phase(s, carrier) == PLAYING
    });
    step_until(&mut server, &mut ada, 3 * TPS, "a point", |s| {
        score(s, carrier) >= 2
    });
    let a = score(&mut server, carrier);
    step_until(&mut server, &mut ada, 2 * TPS, "the next point", |s| {
        score(s, carrier) > a
    });
    assert_eq!(score(&mut server, carrier) - a, 2, "the new code scores 2");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

#[test]
fn a_first_synced_var_is_added_live() {
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    // The referee has no synced var: its first adds a part, which the engine's
    // development reload adds to the world that carries the referee.
    let referee = session.file("referee.pta");
    let edited = referee.replace(
        "component Referee {
",
        "component Referee {
    sync var balanced = 0
",
    );
    let saved = session
        .save("referee.pta", &edited)
        .expect("the edit compiles");
    assert!(saved.warnings.is_empty(), "{:?}", saved.warnings);
    keep(&mut server);
    reload::reloaded_with(&mut server, &mut [&mut ada], MOD_ID);
    assert!(
        support::part_or_none(&mut server, carrier, REFEREE_PUBLIC).is_some(),
        "the world carries the referee's new part"
    );
    assert_eq!(support::first_int(&mut server, carrier, REFEREE_PUBLIC), 0);
    // The round carries on.
    assert_eq!(tasks(&mut server), before);
    let a = score(&mut server, carrier);
    step_until(&mut server, &mut ada, 2 * TPS, "the next point", |s| {
        score(s, carrier) > a
    });
    assert_eq!(phase(&mut server, carrier), PLAYING);
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// A setting renamed with `was` keeps a placed thing's saved value [A1; the owner's
/// decision, 2026-12-05]: the round's `points_to_win`, set to 7 as an editor sets
/// it and saved with the world, is renamed `goal` while the game is off (declared
/// first, so the part's bytes are in a new order); loaded, `goal` is 7, not its
/// default of 100. Renamed without `was`, it starts again at 100.
#[test]
fn a_setting_renamed_with_was_keeps_a_placed_things_value() {
    for (was, want) in [(" was points_to_win", 7), ("", 100)] {
        let tmp = tempfile::tempdir().unwrap();
        let saves = tmp.path().join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        let Round {
            mut session,
            mut server,
            mut ada,
            carrier,
        } = start(tmp.path(), Some(&saves), |s| s);
        set_setting(&mut server, carrier, 3, DynScalar::I64(7));
        step(&mut server, &mut ada, 2);
        ada.leave();
        server.shutdown().expect("a clean shutdown saves the world");

        let edited = session
            .file("king_of_the_hill.pta")
            .replace("    let points_to_win = 100
", "")
            .replace(
                "    let hill: Zone ",
                &format!("    let goal = 100{was}
    let hill: Zone "),
            )
            .replace(">= points_to_win", ">= goal");
        let saved = session
            .save("king_of_the_hill.pta", &edited)
            .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
        eprintln!("the build's warnings: {:?}", saved.warnings);

        let mut server = boot_server(&session.dir, tmp.path(), Some(&saves));
        server.step(2).unwrap();
        let carrier = carrying(&mut server, KOTH).expect("the saved world's carrier");
        let b = bytes_of(&mut server, carrier, KOTH_SETTINGS);
        assert!(!b.is_empty(), "the saved settings");
        let goal = zigzag(varint(&b, &mut 0));
        eprintln!("`goal`{was}: {goal}");
        assert_eq!(goal, want, "`goal`{was} after the load");
    }
}

#[test]
fn field_changes_across_a_save_and_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    std::fs::create_dir_all(&saves).unwrap();
    let Round {
        mut session,
        server,
        mut ada,
        carrier: _,
    } = start(tmp.path(), Some(&saves), |s| s);
    let mut server = server;
    step(&mut server, &mut ada, 2);
    let carrier = carrying(&mut server, KOTH).unwrap();
    let (_, left0) = round(&mut server, carrier);
    let red0 = score(&mut server, carrier);
    let before = tasks(&mut server);
    eprintln!("saved mid-round: {left0} s left, score {red0:?}, task {before:?}");
    ada.leave();
    server.shutdown().expect("a clean shutdown saves the world");

    // While the game is off: rename `time_left` and make it whole seconds (with an
    // upgrade), and add a synced var.
    rename_on_the_hud(&session, "time_left", "seconds_left");
    let edited = whole_seconds(session.file("king_of_the_hill.pta"))
        .replace(
            "    sync var time_left = 0\n",
            "    sync var seconds_left = 0 was time_left\n    sync var round = 0\n",
        )
        .replace(
            "time_left = round(round_length / 1s)",
            "seconds_left = round(round_length / 1s)",
        )
        .replace("while time_left > 0", "while seconds_left > 0")
        .replace("time_left -= 1", "seconds_left -= 1")
        .replace(
            "if let t = old.time_left { time_left = round(t / 1s) }",
            "if let t = old.time_left { seconds_left = round(t / 1s) }",
        );
    let saved = session
        .save("king_of_the_hill.pta", &edited)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    eprintln!("the build's warnings: {:?}", saved.warnings);

    // Load: the saved copy is upgraded and the paused round carries on.
    let mut server = boot_server(&session.dir, tmp.path(), Some(&saves));
    server.step(2).unwrap();
    let carrier = carrying(&mut server, KOTH).expect("the saved world's carrier");
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 0;
    let ph = varint(&b, &mut at);
    let left = zigzag(varint(&b, &mut at));
    let rnd = zigzag(varint(&b, &mut at));
    eprintln!(
        "loaded: phase {ph}, seconds_left {left}, round {rnd}; score {:?}",
        score(&mut server, carrier)
    );
    assert_eq!(ph, PLAYING, "the saved round");
    assert!(
        (left0.round() as i64 - left).abs() <= 1 && left > 0,
        "renamed, and upgraded to whole seconds: {left0} became {left}"
    );
    assert_eq!(rnd, 0, "the new var at its starting value");
    assert_eq!(
        score(&mut server, carrier),
        red0,
        "the scoreboard as it was saved"
    );
    let restored = tasks(&mut server);
    assert_eq!(
        restored, before,
        "the paused round was saved with the world"
    );
    let (mut ada, _) = join(&mut server, "ada", KEEP.with(|k| k.get()).map(|(_, at)| at));
    step(&mut server, &mut ada, 2 * TPS);
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 1;
    let later = zigzag(varint(&b, &mut at));
    eprintln!("two seconds later: {later}");
    assert!(left - later >= 1, "the round carries on in the new code");
    assert_eq!(tasks(&mut server)[0].0, before[0].0, "the same task");
    let starts = titles(&ada)
        .iter()
        .filter(|t| support::is_text(t, "Round starting!"))
        .count();
    ada.leave();
    server.shutdown().expect("a clean shutdown");

    // A second restart, whose edit changes what `wait 1s` keeps: the saved round
    // can't carry on, and `on load` restarts the rounds.
    let edited = session
        .file("king_of_the_hill.pta")
        .replace(
            "        while seconds_left > 0 {",
            "        let bonus = 2\n        while seconds_left > 0 {",
        )
        .replace("score.award(1, to: team)", "score.award(bonus, to: team)")
        .replace("    on player_left(player: Player) {", ON_LOAD);
    session
        .save("king_of_the_hill.pta", &edited)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    let mut server = boot_server(&session.dir, tmp.path(), Some(&saves));
    let (mut ada, _) = join(&mut server, "ada", KEEP.with(|k| k.get()).map(|(_, at)| at));
    let carrier = carrying(&mut server, KOTH).expect("the carrier");
    step_until(&mut server, &mut ada, 4 * TPS, "the countdown again", |s| {
        phase(s, carrier) == COUNTDOWN
    });
    let now = tasks(&mut server);
    assert_eq!(now.len(), 1, "{now:?}");
    assert_ne!(now[0].0, before[0].0, "the rounds started again");
    step(&mut server, &mut ada, 2);
    let again = titles(&ada)
        .iter()
        .filter(|t| support::is_text(t, "Round starting!"))
        .count();
    eprintln!(
        "titles after the second restart: {:?} ({starts} before)",
        titles(&ada)
    );
    assert!(again >= 1, "the countdown began again");
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

/// The reload tick with a field change, against one with a body change, over
/// 2,000 drills (each with the drill component's parts).
#[test]
fn the_cost_of_a_field_change() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_sources(MOD_ID, &dir);
    let mut session = Session::open(&dir, &base());
    let koth = session.file("king_of_the_hill.pta");
    session.save("king_of_the_hill.pta", &koth).unwrap();
    let mut server = boot_server(&dir, tmp.path(), None);
    server.step(5).unwrap();
    let (mut ada, _) = join(&mut server, "ada", None);
    const N: usize = 2_000;
    for k in 0..N {
        let at = glam::Vec3::new((k % 50) as f32 * 2.0, 40.0, (k / 50) as f32 * 2.0);
        spawn(&mut server, "patina-koth:drill", at);
    }
    step(&mut server, &mut ada, 5);
    let drills = server.entities_with(DRILL_PUBLIC).unwrap().len();
    assert_eq!(drills, N);

    let reload = |session: &mut Session, server: &mut Server, ada: &mut Client, src: String| {
        server.start_tick_report().unwrap();
        session.save("drill.pta", &src).unwrap();
        reloaded(server, ada);
        step(server, ada, 2);
        let w = server.take_tick_report(5).unwrap();
        *w.step_us.iter().max().unwrap()
    };
    let drill = session.file("drill.pta");
    // A body edit: no migration.
    let body = drill.replacen("        stage = 1\n", "        stage = 0 + 1\n", 1);
    assert_ne!(body, drill);
    let t_body = reload(&mut session, &mut server, &mut ada, body.clone());
    // A field edit on the same part: every drill migrates.
    let fields = body.replacen("    sync var ", "    sync var added = 0\n    sync var ", 1);
    assert_ne!(fields, body);
    let t_fields = reload(&mut session, &mut server, &mut ada, fields.clone());
    // Another field, a time, then that field made whole seconds by an upgrade: every
    // drill's copy goes through the guest's upgrade.
    let timed = fields.replacen(
        "    sync var added = 0\n",
        "    sync var added = 0\n    sync var timer = 2.5s\n",
        1,
    );
    let t_timed = reload(&mut session, &mut server, &mut ada, timed.clone());
    // `upgrade(old)` reads a release (D09): the timed shape is published first.
    session.release().unwrap();
    reloaded(&mut server, &mut ada);
    step(&mut server, &mut ada, 2);
    let upgraded = timed
        .replacen("    sync var timer = 2.5s\n", "    sync var timer = 0\n", 1)
        .replacen(
            "    on use(player: Player) {",
            "    upgrade(old) {\n        if let t = old.timer { timer = round(t / 1s) }\n    }\n\n    on use(player: Player) {",
            1,
        );
    let t_upgrade = reload(&mut session, &mut server, &mut ada, upgraded);
    let some = server.entities_with(DRILL_PUBLIC).unwrap().len();
    assert_eq!(some, N);
    let per = |a: u32, b: u32| (f64::from(a) - f64::from(b)) / N as f64;
    eprintln!(
        "the reload tick: {t_body} us with a body change; {t_fields} us adding a field over {N} drills ({:.2} us a drill); {t_timed} us adding another; {t_upgrade} us with an upgrade on each ({:.2} us a drill over the plain migration)",
        per(t_fields, t_body),
        per(t_upgrade, t_timed),
    );
    // Every drill was upgraded: 2.5 s became 3 (halves away from zero).
    let timers: Vec<i64> = server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(DRILL_PUBLIC);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .filter_map(|(_, c)| c.get_bytes(id).map(<[u8]>::to_vec))
                .map(|b| {
                    // added, timer, stage, cleanups, presses
                    let mut at = 0;
                    varint(&b, &mut at);
                    zigzag(varint(&b, &mut at))
                })
                .collect()
        })
        .unwrap();
    assert_eq!(timers.len(), N);
    assert!(
        timers.iter().all(|t| *t == 3),
        "upgraded: {:?}",
        &timers[..4]
    );
}
