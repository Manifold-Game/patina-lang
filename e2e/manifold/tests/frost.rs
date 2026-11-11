//! Rung 6 end to end: predicted halves. The frost staff of
//! `examples/scripts/12-frost-staff/frost_staff_predicted.pta`, as the test mod
//! `tests/mods/patina-frost` (cast with the mod's own action, its trace hitting the
//! ground, and a synced count of casts), on a player's body, in a development session
//! with a predicting client (`manifold-mod-test`'s `Presser`: a player whose machine
//! holds the mod's client instance and runs each press's predicted handlers at once,
//! while the server's answers, held back to simulate latency, keep or undo them).
//!
//! - `a_cast_is_predicted_at_once_and_kept`: the press shows its count, its cooldown
//!   and its cue on the presser's machine in the same call, before the server has
//!   heard of it; the answer arrives later and agrees, so nothing is undone. Ten
//!   casts, each aimed differently, all agree.
//! - `a_cast_the_server_refuses_is_undone`: the server's cooldown is running (it
//!   started it, and the presser can't know yet), so the server's run returns early;
//!   the presser's prediction is undone: the count goes back, the cue stops, the
//!   cooldown is the server's again. The divergence names the line in
//!   `scripts/frost_staff.pta` of the first effect that differed.
//! - `a_live_edit_reaches_the_presser`: an edit to the predicted handler (a cast
//!   counts two) reloads the server's code and the presser's own client instance;
//!   the next cast predicts two at once and the server agrees.
//!
//! Costs are printed for the report.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_mod_test::{ModTest, PlayedCue, Presser, PresserOptions, ServeOptions, Server};
use patina_db::Db;
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_manifold::package::{ShapeLedger, write_atomic};
use patina_syntax::LineIndex;

const MOD_ID: &str = "patina-frost";
const SCRIPTS: [&str; 3] = ["frost_staff.pta", "cooldown.pta", "effects.pta"];
const CAST: &str = "patina-frost:cast";
const STAFF_PUBLIC: &str = "patina-frost:frost_staff--public";
const CUE: &str = "base:frost_cast";
const COOLDOWN: &str = "patina-frost:cooldown";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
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

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A data pack for the test's players: a body carrying the staff, the Cooldown it
/// needs and Effects (each a base part and the parts its vars and settings make),
/// and a floor to stand on and aim at.
fn player_pack(dir: &Path) {
    write(
        dir,
        "mod.toml",
        "[package]
id = \"patina-e2e-caster\"
name = \"patina-e2e-caster\"
display_name = \"Patina e2e caster\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1

[assets]
dir = \"assets\"
",
    );
    write(
        dir,
        "data/player/designate.ron",
        "(archetype: \"patina-e2e-caster:body\")\n",
    );
    write(
        dir,
        "data/archetypes/body.ron",
        r#"Archetype(id: "patina-e2e-caster:body", persistence: External,
    components: {
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "patina-e2e-caster:frame"),
        "patina-frost:frost_staff": (),
        "patina-frost:frost_staff--public": (),
        "patina-frost:frost_staff--settings": (),
        "patina-frost:cooldown": (),
        "patina-frost:cooldown--settings": (),
        "patina-frost:effects": (),
        "patina-frost:effects--public": (),
    })
"#,
    );
    write(
        dir,
        "data/player_bodies/frame.ron",
        r#"PlayerBody(id: "patina-e2e-caster:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#,
    );
    write(
        dir,
        "assets/blocks/floor.ron",
        r#"Block(name: "patina-e2e-caster:floor", is_solid: true, render_pass: Opaque,
    textures: All("patina-e2e-caster:block/floor"))
"#,
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        "[\"blocks/floor.ron\"]\n",
    );
}

/// The mod folder and a compiler session over it, as `patina watch` holds one.
struct Session {
    dir: PathBuf,
    db: Db,
    ledger: ShapeLedger,
}

impl Session {
    fn new(dir: PathBuf) -> Self {
        let bundle =
            HostBundle::read_manifold_checkout(&repo().join("engine")).expect("the host bundle");
        let backend = Arc::new(Backend::new(bundle).expect("the backend"));
        let mut db = Db::new(backend);
        let mut assets = patina_sema::Assets::default();
        for root in [dir.clone(), repo().join("tests/mods/base-standins")] {
            for (rel, text) in data_files(&root) {
                patina_manifold::assets::add_data_file(&mut assets, &rel, &text);
            }
        }
        patina_manifold::assets::finish(&mut assets);
        db.set_assets(assets);
        Session {
            dir,
            db,
            ledger: ShapeLedger::default(),
        }
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("scripts").join(name)).unwrap()
    }

    /// Save `src` as `scripts/<name>` and compile the mod: the package is written only
    /// when it compiles. Gives the build's time and the component's size.
    fn save(&mut self, name: &str, src: &str) -> Result<(Duration, usize), Vec<String>> {
        std::fs::write(self.dir.join("scripts").join(name), src).unwrap();
        let started = Instant::now();
        for f in SCRIPTS {
            let text = std::fs::read_to_string(self.dir.join("scripts").join(f)).unwrap();
            self.db.set_file(&format!("scripts/{f}"), text);
        }
        let build = self.db.build(MOD_ID, &self.ledger);
        let took = started.elapsed();
        let Some(linked) = build.linked else {
            return Err(build
                .diagnostics
                .iter()
                .filter(|d| d.is_error())
                .map(|d| {
                    let text = self.db.file(&d.file).unwrap_or_default();
                    let at = LineIndex::new(text).line_col(d.range.start);
                    format!("{}:{}:{} {} {}", d.file, at.line, at.col, d.code, d.message)
                })
                .collect());
        };
        self.ledger = build.ledger;
        // The summary first, then the component: the engine's watch never reads
        // half a build.
        write_atomic(
            &self.dir.join("contract.toml"),
            linked.contract_toml.as_bytes(),
        )
        .unwrap();
        write_atomic(
            &self.dir.join("patina_frost.component.wasm"),
            &linked.component,
        )
        .unwrap();
        Ok((took, linked.component.len()))
    }
}

/// Every `data/` file under a mod folder, by path relative to it.
fn data_files(root: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else if p.extension().is_some_and(|x| x == "ron") {
                let rel = p
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("data"), root, &mut out);
    out
}

/// The staff's synced count: the public part's one var, a postcard `i64`.
fn casts_of(bytes: &[u8]) -> i64 {
    let (mut v, mut shift, mut at) = (0u64, 0, 0);
    loop {
        let x = bytes[at];
        at += 1;
        v |= u64::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            break;
        }
    }
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

fn shown_casts(p: &Presser) -> i64 {
    casts_of(
        &p.shown(STAFF_PUBLIC)
            .expect("the presser's body shows its staff"),
    )
}

fn server_casts(server: &mut Server, player: u64) -> i64 {
    let bytes = server
        .with_world(move |world| {
            let entity = world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .player_entity(player)
                .expect("the player's body");
            world
                .hecs_ref()
                .get::<&manifold_engine::DynComponents>(entity)
                .ok()
                .and_then(|c| {
                    c.get_bytes(patina_manifold::decls::type_id(STAFF_PUBLIC))
                        .map(<[u8]>::to_vec)
                })
                .unwrap_or_default()
        })
        .unwrap();
    casts_of(&bytes)
}

/// Start the presser's staff cooldown on the server only.
fn start_server_cooldown(server: &mut Server, player: u64) {
    server
        .with_world(move |world| {
            let entity = world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .player_entity(player)
                .expect("the player's body");
            manifold_server_state::reactions::start_cooldown(
                world,
                entity,
                manifold_gameplay::reaction::CooldownKey::of(COOLDOWN),
                0,
                1_000_000,
            );
        })
        .unwrap();
}

fn script_problems(server: &mut Server) -> Vec<String> {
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

/// The line of the first line of `file` holding `needle`.
fn line_of(text: &str, needle: &str) -> usize {
    text.lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no `{needle}`"))
        + 1
}

struct Rig {
    session: Session,
    server: Server,
    presser: Presser,
    player: u64,
    _tmp: tempfile::TempDir,
}

fn rig() -> Option<Rig> {
    if !repo().join("engine/crates/manifold-mod-test").exists() {
        eprintln!("no engine linked at engine/; skipped");
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD_ID);
    copy_dir(&repo().join("tests/mods/patina-frost"), &dir);
    let mut session = Session::new(dir.clone());
    let staff = session.file("frost_staff.pta");
    let (took, size) = session
        .save("frost_staff.pta", &staff)
        .expect("the staff compiles");
    eprintln!(
        "a full build of patina-frost took {} ms; the component is {size} bytes (one module: the server half and the client half are the same code)",
        took.as_millis()
    );
    let players = tmp.path().join("patina-e2e-caster");
    player_pack(&players);
    let booted = ModTest::at(&dir)
        .with_dev_mod(repo().join("tests/mods/base-standins"))
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-caster:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Caster",
            PresserOptions {
                latency_ticks: LATENCY,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    // Look down at the floor: both machines trace the same ray to it.
    presser.look(0.0, -1.4);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    let player = presser.player_id().expect("joined");
    presser.take_cues();
    Some(Rig {
        session,
        server,
        presser,
        player,
        _tmp: tmp,
    })
}

/// Step until the presser has no reaction waiting for its answer; the steps taken
/// and every cue stopped meanwhile.
fn until_answered(server: &mut Server, presser: &mut Presser) -> (u32, Vec<u64>) {
    let (n, stopped, _) = until_answered_timed(server, presser);
    (n, stopped)
}

/// [`until_answered`], with how long each step took (the server's tick and the
/// presser reading what arrived, answers and undoing included).
fn until_answered_timed(
    server: &mut Server,
    presser: &mut Presser,
) -> (u32, Vec<u64>, Vec<Duration>) {
    let mut stopped = Vec::new();
    let mut times = Vec::new();
    for n in 1..200 {
        let started = Instant::now();
        server
            .step_with_pressers(&mut [], &mut [presser], 1)
            .unwrap();
        times.push(started.elapsed());
        stopped.extend(presser.take_cues().stopped);
        if presser.ledger_len() == 0 {
            return (n, stopped, times);
        }
    }
    panic!("no answer: {:?}", script_problems(server));
}

/// The cooldown's length (1 s) and a margin, in ticks.
const RECHARGE: u32 = 50;

#[test]
fn a_cast_is_predicted_at_once_and_kept() {
    let Some(Rig {
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    assert_eq!(shown_casts(&presser), 0);
    assert!(presser.cooldown_ready(COOLDOWN));

    // The press: everything the presser's machine predicts shows in the same call,
    // before the server has the input.
    let started = Instant::now();
    let tick = presser.press(CAST).unwrap();
    let predict = started.elapsed();
    assert_eq!(shown_casts(&presser), 1, "the count, at once");
    assert!(!presser.cooldown_ready(COOLDOWN), "the recharge, at once");
    let cues = presser.take_cues();
    assert_eq!(cues.keys(), [CUE], "the cue, at once");
    assert_eq!(presser.ledger_len(), 1);
    assert_eq!(
        server_casts(&mut server, player),
        0,
        "the server hasn't run it yet"
    );

    // The answer comes a round trip later and agrees: nothing is undone.
    let (steps, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty(), "nothing undone: {stopped:?}");
    assert_eq!(
        server_casts(&mut server, player),
        1,
        "the server cast it too"
    );
    assert_eq!(shown_casts(&mut presser), 1);
    assert!(
        steps >= LATENCY,
        "the answer took a round trip ({steps} ticks, input tick {tick})"
    );
    assert!(presser.divergences().is_empty() && presser.local_problems().is_empty());
    eprintln!(
        "a predicted cast showed in {} us on the presser (the press: input sent, the handler run in the client instance); the server's answer kept it {steps} ticks later",
        predict.as_micros()
    );

    // Ten more casts, each aimed elsewhere at the floor: the two machines decide the
    // same every time.
    let mut times = Vec::new();
    for k in 0..10u32 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], RECHARGE)
            .unwrap();
        presser.look(0.3 * k as f32, -1.0 - 0.05 * k as f32);
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 2)
            .unwrap();
        let started = Instant::now();
        presser.press(CAST).unwrap();
        times.push(started.elapsed());
        assert_eq!(shown_casts(&presser), 2 + i64::from(k));
        assert_eq!(presser.take_cues().keys(), [CUE]);
        let (_, stopped) = until_answered(&mut server, &mut presser);
        assert!(stopped.is_empty(), "cast {k} undone");
    }
    assert_eq!(server_casts(&mut server, player), 11);
    assert!(
        presser.divergences().is_empty() && presser.local_problems().is_empty(),
        "{:?} {:?}",
        presser.divergences(),
        presser.local_problems()
    );
    assert!(
        script_problems(&mut server).is_empty(),
        "{:?}",
        script_problems(&mut server)
    );
    times.sort();
    eprintln!(
        "a predicted cast on the presser: median {} us, max {} us over 10",
        times[5].as_micros(),
        times[9].as_micros()
    );
    server.shutdown().unwrap();
}

#[test]
fn a_cast_the_server_refuses_is_undone() {
    let Some(Rig {
        session,
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    // A presser comparing predictions records why they differed.
    server.watch_scripts(&mut presser).unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 20)
        .unwrap();
    assert!(presser.compares_predictions());
    presser.take_cues();

    // The server's cooldown is running (it started it), which the presser can't know
    // yet: the server's run will return at its first line.
    start_server_cooldown(&mut server, player);
    presser.press(CAST).unwrap();
    assert_eq!(shown_casts(&presser), 1, "predicted");
    let cue = presser.take_cues();
    assert_eq!(cue.keys(), [CUE]);
    let cue_id = match &cue.played[0] {
        PlayedCue::Sound { id, .. } => *id,
        other => panic!("{other:?}"),
    };

    // The answer differs: the prediction is undone, its cue stopped.
    let (steps, stopped, times) = until_answered_timed(&mut server, &mut presser);
    let undo = *times.last().unwrap();
    let mut others = times[..times.len() - 1].to_vec();
    others.sort();
    let typical = others[others.len() / 2];
    assert_eq!(stopped, vec![cue_id], "the cue stopped where it plays");
    assert_eq!(shown_casts(&presser), 0, "the server's count shows again");
    assert_eq!(server_casts(&mut server, player), 0);
    assert!(
        !presser.cooldown_ready(COOLDOWN),
        "the server's cooldown reached the presser"
    );
    // Nothing lasting: a while later the presser shows exactly the server's state.
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 20)
        .unwrap();
    assert_eq!(shown_casts(&presser), 0);
    assert!(presser.take_cues().played.is_empty());

    // The divergence names the line of the first effect that differed.
    let divergences = presser.divergences();
    assert_eq!(divergences.len(), 1, "{divergences:?}");
    let d = &divergences[0];
    let src = session.file("frost_staff.pta");
    let lines = [
        line_of(&src, "casts += 1"),
        line_of(&src, "cooldown.start_for(holder)"),
        line_of(&src, "play_cue("),
    ];
    let named = lines
        .iter()
        .find(|l| d.reason.contains(&format!("scripts/frost_staff.pta:{l}:")))
        .unwrap_or_else(|| panic!("no frost_staff.pta line in: {}", d.reason));
    assert!(
        d.frames
            .iter()
            .any(|f| f.at.as_ref().is_some_and(|p| p.line as usize == *named)),
        "{:?}",
        d.frames
    );
    eprintln!("the divergence: {}", d.reason);
    eprintln!(
        "the undo came {steps} ticks after the press; the step that undid it took {} us, a step before it {} us (median)",
        undo.as_micros(),
        typical.as_micros()
    );
    server.shutdown().unwrap();
}

#[test]
fn a_live_edit_reaches_the_presser() {
    let Some(Rig {
        mut session,
        mut server,
        mut presser,
        player,
        _tmp,
        ..
    }) = rig()
    else {
        return;
    };
    presser.press(CAST).unwrap();
    until_answered(&mut server, &mut presser);
    assert_eq!(shown_casts(&presser), 1);

    // Save: a cast counts two. The server's code watch reloads it, and the presser's
    // own client instance is swapped too.
    let staff = session.file("frost_staff.pta");
    let edited = staff.replace("casts += 1", "casts += 2");
    let saved = Instant::now();
    session
        .save("frost_staff.pta", &edited)
        .expect("it compiles");
    let mut swapped = None;
    for _ in 0..2000 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        if let Some((_, outcome)) = presser.code_reloads().first() {
            assert!(
                outcome.is_ok(),
                "the presser's instance swapped: {outcome:?}"
            );
            swapped = Some(saved.elapsed());
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let swapped = swapped.expect("the presser's code reloaded");
    eprintln!(
        "save to the presser's new client instance: {} ms (the watch polls twice a second)",
        swapped.as_millis()
    );
    server
        .step_with_pressers(&mut [], &mut [&mut presser], RECHARGE)
        .unwrap();
    presser.take_cues();

    // The new code predicts: two at once, and the server's new code agrees.
    presser.press(CAST).unwrap();
    assert_eq!(
        shown_casts(&presser),
        3,
        "the new code's prediction, at once"
    );
    let (_, stopped) = until_answered(&mut server, &mut presser);
    assert!(stopped.is_empty(), "the server agreed: nothing undone");
    assert_eq!(server_casts(&mut server, player), 3);
    assert_eq!(shown_casts(&presser), 3);
    assert!(presser.divergences().is_empty() && presser.local_problems().is_empty());
    server.shutdown().unwrap();
}
