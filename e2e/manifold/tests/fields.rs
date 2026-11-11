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
//! - `a_type_changed_with_an_upgrade`: `time_left` becomes whole seconds, and
//!   `upgrade(old)` carries the value over (`round(t / 1s)`).
//! - `fields_and_a_wait_changed_together`: one edit changes the round's fields and
//!   what `play_round`'s `wait 1s` keeps; the engine drops the paused round
//!   (`tasks.take-lost`), and the new `on load` restarts the rounds.
//! - `an_edit_the_engine_refuses`: a first synced var on `Sides` adds a part; the
//!   compiler says so at its line, the engine refuses it, and the round carries on
//!   in the old code.
//! - `field_changes_across_a_save_and_a_restart`: save, quit, rename and change a
//!   type, load: the saved copy upgrades and the paused round carries on; then a
//!   second restart whose edit moves a wait loses the round, and `on load`
//!   restarts it.
//! - `the_cost_of_a_field_change`: the reload tick with a field change against one
//!   with a body change, over 2,000 entities with the changed component.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_ecs::{Entity, VoxelWorld};
use manifold_engine::dyn_value::DynScalar;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use patina_db::Db;
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, write_atomic};
use patina_syntax::LineIndex;

const MOD_ID: &str = "patina-koth";
const SCRIPTS: [&str; 3] = ["king_of_the_hill.pta", "scoreboard.pta", "drill.pta"];
const KOTH: &str = "patina-koth:king_of_the_hill";
const KOTH_PUBLIC: &str = "patina-koth:king_of_the_hill--public";
const KOTH_SETTINGS: &str = "patina-koth:king_of_the_hill--settings";
const SCORE_PUBLIC: &str = "patina-koth:scoreboard--public";
const DRILL_PUBLIC: &str = "patina-koth:drill--public";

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

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn linked() -> bool {
    let ok = repo().join("engine/crates/manifold-mod-test").exists();
    if !ok {
        eprintln!("no engine linked at engine/; skipped");
    }
    ok
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s.ends_with(".component.wasm") || s == "contract.toml" || s == ".patina" {
            continue;
        }
        if p.is_dir() {
            copy_dir(&p, &to.join(&name));
        } else {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

/// A data pack whose only job is a body for the test's players.
fn player_pack(dir: &Path) {
    let write = |rel: &str, text: &str| {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "mod.toml",
        "[package]
id = \"patina-e2e-player\"
name = \"patina-e2e-player\"
display_name = \"Patina e2e player\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1
",
    );
    write(
        "data/player/designate.ron",
        "(archetype: \"patina-e2e-player:body\")
",
    );
    write(
        "data/archetypes/body.ron",
        r#"Archetype(id: "patina-e2e-player:body", persistence: External,
    components: {
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "patina-e2e-player:frame"),
    })
"#,
    );
    write(
        "data/player_bodies/frame.ron",
        r#"PlayerBody(id: "patina-e2e-player:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#,
    );
}

/// The mod folder and a compiler session over it, as `patina watch` holds one.
struct Session {
    dir: PathBuf,
    db: Db,
    ledger: ShapeLedger,
}

/// A build: its time and its warnings, rendered as `file:line:col code message`.
struct Saved {
    took: Duration,
    warnings: Vec<String>,
}

impl Session {
    fn new(dir: PathBuf) -> Self {
        let bundle =
            HostBundle::read_manifold_checkout(&repo().join("engine")).expect("the host bundle");
        let backend = Arc::new(Backend::new(bundle).expect("the backend"));
        let mut db = Db::new(backend);
        db.set_uses(patina_manifold::package::uses_of_mod_toml(
            &std::fs::read_to_string(dir.join("mod.toml")).unwrap(),
        ));
        Session {
            dir,
            db,
            ledger: ShapeLedger::default(),
        }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("scripts").join(name)).unwrap()
    }

    fn render(&self, d: &patina_sema::Diagnostic) -> String {
        let text = self.db.file(&d.file).unwrap_or_default();
        let at = LineIndex::new(text).line_col(d.range.start);
        format!("{}:{}:{} {} {}", d.file, at.line, at.col, d.code, d.message)
    }

    /// Save `src` as `scripts/<name>` and compile the mod: the package is written only
    /// when it compiles.
    fn save(&mut self, name: &str, src: &str) -> Result<Saved, Vec<String>> {
        std::fs::write(self.dir.join("scripts").join(name), src).unwrap();
        let started = Instant::now();
        for f in SCRIPTS {
            let text = std::fs::read_to_string(self.dir.join("scripts").join(f)).unwrap();
            self.db.set_file(&format!("scripts/{f}"), text);
        }
        let build = self.db.build(MOD_ID, &self.ledger);
        let took = started.elapsed();
        let Some(linked) = &build.linked else {
            return Err(build
                .diagnostics
                .iter()
                .filter(|d| d.is_error())
                .map(|d| self.render(d))
                .collect());
        };
        let warnings = build
            .diagnostics
            .iter()
            .filter(|d| !d.is_error())
            .map(|d| self.render(d))
            .collect();
        self.ledger = build.ledger.clone();
        write_atomic(
            &self.dir.join("contract.toml"),
            linked.contract_toml.as_bytes(),
        )
        .unwrap();
        write_atomic(
            &self.dir.join("patina_koth.component.wasm"),
            &linked.component,
        )
        .unwrap();
        Ok(Saved { took, warnings })
    }

    /// Edit `scripts/king_of_the_hill.pta` and save it.
    fn edit(&mut self, f: impl Fn(String) -> String) -> Saved {
        let before = self.file("king_of_the_hill.pta");
        let after = f(before.clone());
        assert_ne!(after, before, "the edit changes the file");
        self.save("king_of_the_hill.pta", &after)
            .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"))
    }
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

fn reloads(server: &Server) -> usize {
    server
        .log()
        .iter()
        .filter(|r| r.message.starts_with("code watch") && r.message.contains("`patina-koth`"))
        .count()
}

fn log_has(server: &Server, needle: &str) -> Option<String> {
    server
        .log()
        .into_iter()
        .map(|r| r.message)
        .find(|m| m.contains(needle))
}

/// Step until the code watch has answered `n` saves (a reload or a refusal).
fn wait_for_watch(server: &mut Server, clients: &mut [&mut Client], n: usize) -> Duration {
    let started = Instant::now();
    while reloads(server) < n {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the watch never answered: {:#?}",
            server.warnings()
        );
        keep(server);
        server.step_with(clients, 1).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    started.elapsed()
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

/// Red's and Blue's points.
fn score(server: &mut Server, carrier: u64) -> (i64, i64) {
    let b = bytes_of(server, carrier, SCORE_PUBLIC);
    if b.is_empty() {
        return (0, 0);
    }
    let mut at = 0;
    let red = zigzag(varint(&b, &mut at));
    let blue = zigzag(varint(&b, &mut at));
    (red, blue)
}

fn pts(s: (i64, i64)) -> i64 {
    s.0.max(s.1)
}

fn set_setting(server: &mut Server, entity: u64, field: u16, value: DynScalar) {
    server
        .with_world(move |world| {
            let id = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(entity).unwrap(),
            );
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

/// The mod's paused calls: each task's id and frames (function, site, layout).
fn tasks(server: &mut Server) -> Vec<(u64, Vec<(u32, u32, u64)>)> {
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
        player_pack(&players);
    }
    let booted = ModTest::at(dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut options = ServeOptions::default().development();
    if let Some(s) = saves {
        options = options.saves_in(s);
    }
    booted.serve_with(options).expect("a development session")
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
    copy_dir(&repo().join("tests/mods/patina-koth"), &dir);
    let mut session = Session::new(dir.clone());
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
        pts(score(s, carrier)) >= 2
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
    if !linked() {
        return;
    }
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
    let saved = session.edit(|s| {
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
    let took = wait_for_watch(&mut server, &mut [&mut ada], 1);
    let line = log_has(&server, "code watch: reloaded `patina-koth`").expect("it reloaded");
    eprintln!(
        "built in {} ms, reloaded {} ms after the save: {line}",
        saved.took.as_millis(),
        took.as_millis()
    );
    assert!(
        line.contains("king_of_the_hill--public"),
        "migrated: {line}"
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
        left > 0.0 && left <= left0 && left0 - left < 3.0,
        "the time is kept"
    );
    let after = tasks(&mut server);
    assert_eq!(
        after, before,
        "the paused round carries on: same task, same frames"
    );

    // The client was told, and is sent the new layout without leaving.
    step(&mut server, &mut ada, 3);
    let told: Vec<_> = ada
        .code_reloads()
        .iter()
        .filter(|r| r.mod_id == MOD_ID)
        .collect();
    assert_eq!(told.len(), 1, "one code reload: {told:?}");
    assert!(!told[0].components.is_empty(), "with the changed layout");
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
    if !linked() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    let (_, left0) = round(&mut server, carrier);
    let saved = session.edit(|s| {
        s.replace(
            "    sync var time_left = 0s\n",
            "    sync var seconds_left = 0s was time_left\n",
        )
        .replace("time_left = round_length", "seconds_left = round_length")
        .replace("while time_left > 0", "while seconds_left > 0")
        .replace("time_left -= 1s", "seconds_left -= 1s")
    });
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    wait_for_watch(&mut server, &mut [&mut ada], 1);
    let line = log_has(&server, "code watch: reloaded `patina-koth`").expect("it reloaded");
    eprintln!("{line}");
    let (ph, left) = round(&mut server, carrier);
    eprintln!("time_left {left0} before, seconds_left {left} after");
    assert_eq!(ph, PLAYING);
    assert!(
        left > 0.0 && left <= left0 && left0 - left < 3.0,
        "the value carries over under its new name"
    );
    assert_eq!(tasks(&mut server), before, "the paused round carries on");
    let l1 = round(&mut server, carrier).1;
    step(&mut server, &mut ada, 2 * TPS);
    let l2 = round(&mut server, carrier).1;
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
    if !linked() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    let (_, left0) = round(&mut server, carrier);
    let saved = session.edit(whole_seconds);
    assert!(
        saved.warnings.is_empty(),
        "applies live: {:?}",
        saved.warnings
    );
    wait_for_watch(&mut server, &mut [&mut ada], 1);
    let line = log_has(&server, "code watch: reloaded `patina-koth`").expect("it reloaded");
    eprintln!("{line}");
    let b = bytes_of(&mut server, carrier, KOTH_PUBLIC);
    let mut at = 0;
    let ph = varint(&b, &mut at);
    let left = zigzag(varint(&b, &mut at));
    assert_eq!(at, b.len(), "the part is phase and an int now");
    eprintln!("time_left: {left0} s (a time) before, {left} (an int) after");
    assert_eq!(ph, PLAYING);
    assert!(
        left > 0 && (left0.round() as i64 - left).abs() <= 2,
        "the upgrade carried the value over"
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
    if !linked() {
        return;
    }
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
        .filter(|t| *t == "Round starting!")
        .count();
    // One save: a new synced var (the fields change), a local `wait 1s` keeps (the
    // wait changes), and `on load` to restart what is lost.
    let saved = session.edit(|s| {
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
    wait_for_watch(&mut server, &mut [&mut ada], 1);
    eprintln!(
        "{}",
        log_has(&server, "code watch: reloaded `patina-koth`").expect("it reloaded")
    );
    // The old code ran over the round's old layout, so it is unloaded at once and
    // the paused round is lost; `on load` starts the rounds again.
    step_until(&mut server, &mut ada, 2 * TPS, "the countdown again", |s| {
        phase(s, carrier) == COUNTDOWN
    });
    eprintln!(
        "{}",
        log_has(&server, "was dropped").expect("the round was dropped")
    );
    let after = tasks(&mut server);
    assert_eq!(after.len(), 1, "one round again: {after:?}");
    assert_ne!(after[0].0, before[0].0, "a new task");
    step(&mut server, &mut ada, 2);
    let again = titles(&ada)
        .iter()
        .filter(|t| *t == "Round starting!")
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
        pts(score(s, carrier)) >= 2
    });
    let a = pts(score(&mut server, carrier));
    step_until(&mut server, &mut ada, 2 * TPS, "the next point", |s| {
        pts(score(s, carrier)) > a
    });
    assert_eq!(
        pts(score(&mut server, carrier)) - a,
        2,
        "the new code scores 2"
    );
    assert!(
        problems(&mut server).is_empty(),
        "{:?}",
        problems(&mut server)
    );
}

#[test]
fn an_edit_the_engine_refuses() {
    if !linked() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let Round {
        mut session,
        mut server,
        mut ada,
        carrier,
    } = start(tmp.path(), None, |s| s);
    let before = tasks(&mut server);
    // `Sides` has no synced var: its first adds a part, an added component.
    let sides = session.file("scoreboard.pta");
    let edited = sides.replace(
        "component Sides {\n",
        "component Sides {\n    sync var balanced = 0\n",
    );
    let saved = session
        .save("scoreboard.pta", &edited)
        .expect("the edit compiles");
    eprintln!("the compiler: {:#?}", saved.warnings);
    assert_eq!(saved.warnings.len(), 1, "{:?}", saved.warnings);
    let w = &saved.warnings[0];
    assert!(
        w.starts_with("scripts/scoreboard.pta:37:14 P0970 this edit needs a restart"),
        "{w}"
    );
    assert!(w.contains("sides--public"), "{w}");
    wait_for_watch(&mut server, &mut [&mut ada], 1);
    let refused = log_has(&server, "code watch: `patina-koth` needs a restart")
        .expect("the engine refuses it");
    eprintln!("the engine: {refused}");
    assert!(refused.contains("a component was added"), "{refused}");
    // The round carries on in the code it had.
    assert_eq!(tasks(&mut server), before);
    let a = pts(score(&mut server, carrier));
    step_until(&mut server, &mut ada, 2 * TPS, "the next point", |s| {
        pts(score(s, carrier)) > a
    });
    assert_eq!(phase(&mut server, carrier), PLAYING);
}

#[test]
fn field_changes_across_a_save_and_a_restart() {
    if !linked() {
        return;
    }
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
        .filter(|t| *t == "Round starting!")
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
    eprintln!(
        "{}",
        log_has(&server, "was dropped").expect("the saved round was dropped")
    );
    let now = tasks(&mut server);
    assert_eq!(now.len(), 1, "{now:?}");
    assert_ne!(now[0].0, before[0].0, "the rounds started again");
    step(&mut server, &mut ada, 2);
    let again = titles(&ada)
        .iter()
        .filter(|t| *t == "Round starting!")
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
    if !linked() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_dir(&repo().join("tests/mods/patina-koth"), &dir);
    let mut session = Session::new(dir.clone());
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

    let reload =
        |session: &mut Session, server: &mut Server, ada: &mut Client, n: usize, src: String| {
            server.start_tick_report().unwrap();
            session.save("drill.pta", &src).unwrap();
            wait_for_watch(server, &mut [ada], n);
            step(server, ada, 2);
            let w = server.take_tick_report(5).unwrap();
            *w.step_us.iter().max().unwrap()
        };
    let drill = session.file("drill.pta");
    // A body edit: no migration.
    let body = drill.replacen("        stage = 1\n", "        stage = 0 + 1\n", 1);
    assert_ne!(body, drill);
    let t_body = reload(&mut session, &mut server, &mut ada, 1, body.clone());
    // A field edit on the same part: every drill migrates.
    let fields = body.replacen("    sync var ", "    sync var added = 0\n    sync var ", 1);
    assert_ne!(fields, body);
    let t_fields = reload(&mut session, &mut server, &mut ada, 2, fields.clone());
    let line = log_has(&server, "drill--public").unwrap_or_default();
    eprintln!("{line}");
    // Another field, a time, then that field made whole seconds by an upgrade: every
    // drill's copy goes through the guest's upgrade.
    let timed = fields.replacen(
        "    sync var added = 0\n",
        "    sync var added = 0\n    sync var timer = 2.5s\n",
        1,
    );
    let t_timed = reload(&mut session, &mut server, &mut ada, 3, timed.clone());
    let upgraded = timed
        .replacen("    sync var timer = 2.5s\n", "    sync var timer = 0\n", 1)
        .replacen(
            "    on use(player: Player) {",
            "    upgrade(old) {\n        if let t = old.timer { timer = round(t / 1s) }\n    }\n\n    on use(player: Player) {",
            1,
        );
    let t_upgrade = reload(&mut session, &mut server, &mut ada, 4, upgraded);
    let line = log_has(&server, "timer").unwrap_or_default();
    eprintln!("{line}");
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
