//! Rung 14, stage 6: the grapple's rope, client code, in the engine (`specs/rung-14.md`).
//! The compiled grapple (`tests/mods/patina-grapple`) with the example's
//! `grapple_rope.pta` beside it, on the player's body, in a development session; a
//! presser (the player's own machine) and a viewer (another player's machine, the
//! engine's harness client that sees and draws, E1):
//!
//! - the rope is drawn on the presser's machine while the grapple is held, from the
//!   body's hand to the anchor with the setting's sag, and not after it lets go;
//! - an observer's machine draws the presser's rope too, and stops when the presser
//!   leaves its view;
//! - the sag edited as a setting reaches the observer's drawing;
//! - a body with the grapple but not the rope draws none;
//! - the server runs no client code;
//! - an edit to `on frame` reaches every machine's copy.
//!
//! - a mod gaining its first frame code by a reload draws from the next frame (E2);
//! - `me` is this machine's own body (E4).
//!
//! - a client `var` is kept per entity on each machine (E5);
//! - a fault in one body's `on frame` is a problem in that machine's log (E8).
//!
//! - a client var is untouched by a predicted run that fails on the presser's
//!   machine.

mod support;

use manifold_client_state::overlay::protocol::{FramePoint, FrameShape};
use manifold_mod_test::{
    DrawnShape, ModTest, Presser, PresserOptions, ServeOptions, Server, Viewer, ViewerOptions,
};
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-grapple";
const GRAPPLE: &str = "patina-grapple:grapple";
const PUBLIC: &str = "patina-grapple:grapple--public";
const ROPE: &str = "patina-grapple:grapple_rope";
const ROPE_SETTINGS: &str = "patina-grapple:grapple_rope--settings";
const DT: f32 = 1.0 / 60.0;

/// The grapple's parts a body carries, without the rope.
const GRAPPLE_PARTS: &[&str] = &[
    "patina-grapple:grapple",
    "patina-grapple:grapple--public",
    "patina-grapple:grapple--settings",
    "base:cooldown",
    "base:cooldown--settings",
    "patina-grapple:spotter",
    "patina-grapple:spotter--public",
];

struct Rig {
    session: Session,
    server: Server,
    presser: Presser,
    viewer: Viewer,
    _tmp: tempfile::TempDir,
}

/// The example's rope.
fn example_rope() -> String {
    std::fs::read_to_string(repo().join("examples/scripts/08-grapple/grapple_rope.pta")).unwrap()
}

fn rig() -> Rig {
    rig_with(&example_rope(), &[], &[])
}

/// The rig with `rope` as `grapple_rope.pta`, `extra` scripts beside it, and
/// `extra_parts` on every player's body.
fn rig_with(rope: &str, extra: &[(&str, &str)], extra_parts: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    std::fs::write(dir.join("scripts/grapple_rope.pta"), rope).unwrap();
    for (name, text) in extra {
        std::fs::write(dir.join("scripts").join(name), text).unwrap();
    }
    // The stand-ins' data, and base-logic's Cooldown and base-player's Pull with what
    // they need (ladder-on-base).
    let deps = support::standins_and_base(&["base-logic", "base-player"]);
    let mut session = Session::open(&dir, &deps);
    let grapple = session.file("grapple.pta");
    session
        .save("grapple.pta", &grapple)
        .expect("the grapple and its rope compile");
    let players = tmp.path().join("patina-e2e-rope");
    let mut carried: Vec<&str> = GRAPPLE_PARTS.to_vec();
    carried.extend([ROPE, ROPE_SETTINGS]);
    carried.extend(extra_parts);
    player_pack(&players, "patina-e2e-rope", &carried, true);
    support::players_on_base_player(&players);
    // A thing with the grapple and no rope: its anchor shows, and nothing draws it.
    let parts: String = GRAPPLE_PARTS
        .iter()
        .map(|p| format!("        \"{p}\": (),\n"))
        .collect();
    support::write(
        &players,
        "data/archetypes/hooked.ron",
        &format!(
            "Archetype(id: \"patina-e2e-rope:hooked\", persistence: External,\n    components: {{\n        \"manifold-sim:position\": (),\n{parts}    }},\n)\n"
        ),
    );
    let mut test = ModTest::at(&dir);
    for d in &deps {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-rope:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Hooker",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a predicting player joins");
    let mut viewer = server
        .join_viewer("Watcher", ViewerOptions { player_model: None })
        .expect("another player joins");
    server
        .step_with_viewers(&mut [&mut presser], &mut [&mut viewer], 60)
        .unwrap();
    Rig {
        session,
        server,
        presser,
        viewer,
        _tmp: tmp,
    }
}

impl Rig {
    fn step(&mut self, ticks: u32) {
        self.server
            .step_with_viewers(&mut [&mut self.presser], &mut [&mut self.viewer], ticks)
            .unwrap();
    }

    /// Look ahead and down at the floor (as rung 7's test aims), then hold the
    /// grapple for `ticks` input ticks.
    fn hook(&mut self, ticks: u32) {
        self.presser.look(0.0, -0.3);
        self.step(10);
        for _ in 0..ticks {
            self.presser.hold(&[GRAPPLE]).unwrap();
            self.step(1);
        }
    }

    /// The anchor the presser's machine shows.
    fn anchor(&self) -> Option<[f64; 3]> {
        anchor_of(&support::presser_part(&self.presser, PUBLIC)?)
    }
}

fn anchor_of(bytes: &[u8]) -> Option<[f64; 3]> {
    if bytes.first().copied().unwrap_or(0) == 0 {
        return None;
    }
    let f = |k: usize| f64::from_le_bytes(bytes[1 + 8 * k..9 + 8 * k].try_into().unwrap());
    Some([f(0), f(1), f(2)])
}

fn ropes(shapes: &[DrawnShape]) -> Vec<(f32, [f64; 3], [f64; 3])> {
    shapes
        .iter()
        .filter_map(|s| match &s.shape {
            FrameShape::Rope { sag, .. } => {
                let (from, to) = s.ends()?;
                Some((*sag, from, to))
            }
            _ => None,
        })
        .collect()
}

fn near(a: [f64; 3], b: [f64; 3], within: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= within)
}

#[test]
fn the_rope_is_drawn_on_the_pressers_machine_while_held() {
    let mut r = rig();
    r.presser.frame(DT);
    assert!(r.presser.shapes(MOD).is_empty(), "no anchor, no rope");

    r.hook(5);
    let anchor = r.anchor().expect("the grapple is anchored");
    let report = r.presser.frame(DT);
    let drawn = ropes(&r.presser.shapes(MOD));
    eprintln!(
        "rope on the presser: {drawn:?}; anchor {anchor:?}; frame {report:?}; rope part {:?}",
        support::presser_part(&r.presser, ROPE),
    );
    assert_eq!(drawn.len(), 1, "one rope");
    let (sag, from, to) = drawn[0];
    assert_eq!(sag, 0.15, "the setting's sag");
    assert!(near(to, anchor, 1e-6), "to the anchor");
    // The presser draws no model of its own body: its hand is its root (D3).
    let body = r.presser.position();
    let body = [f64::from(body.x), f64::from(body.y), f64::from(body.z)];
    assert!(near(from, body, 2.0), "from the body: {from:?} by {body:?}");

    // Let go: the pull ends, the anchor with it, and the rope.
    r.step(20);
    assert_eq!(r.anchor(), None, "let go");
    r.presser.frame(DT);
    assert!(r.presser.shapes(MOD).is_empty(), "no rope after letting go");
}

#[test]
fn an_observers_machine_draws_it_and_stops_when_it_leaves_view() {
    let mut r = rig();
    r.hook(5);
    let anchor = r.anchor().expect("the grapple is anchored");
    r.viewer.frame(DT);
    let drawn = ropes(&r.viewer.shapes(MOD));
    eprintln!("rope on the observer: {drawn:?}; anchor {anchor:?}");
    assert_eq!(
        drawn.len(),
        1,
        "the presser's rope, on the observer's machine"
    );
    assert!(near(drawn[0].2, anchor, 1e-6), "to the anchor");
    // The presser's body and the observer's own carry the rope; only the presser's
    // is anchored.
    let carrying = r.viewer.entities_with(ROPE);
    assert_eq!(carrying.len(), 2, "both bodies carry the rope");

    // The presser goes far away, still holding: out of the observer's view.
    let player = r.presser.player_id().unwrap();
    let body = support::body_of(&mut r.server, player).unwrap();
    support::place(&mut r.server, body, glam::Vec3::new(4_000.0, 40.0, 4_000.0));
    // An entity leaves a client's view after 40 ticks beyond its view radius and
    // margin (the engine's interest hysteresis).
    for _ in 0..80 {
        r.presser.hold(&[GRAPPLE]).unwrap();
        r.step(1);
    }
    assert_eq!(
        r.viewer.entities_with(ROPE).len(),
        1,
        "the presser left the observer's view: its own body is left"
    );
    r.viewer.frame(DT);
    assert!(ropes(&r.viewer.shapes(MOD)).is_empty(), "no rope drawn");
}

#[test]
fn the_sag_edited_as_a_setting_reaches_the_observers_drawing() {
    let mut r = rig();
    let player = r.presser.player_id().unwrap();
    let body = support::body_of(&mut r.server, player).unwrap();
    support::set_setting(
        &mut r.server,
        body,
        ROPE_SETTINGS,
        0,
        manifold_engine::dyn_value::DynScalar::F64(0.4),
    );
    r.hook(5);
    r.viewer.frame(DT);
    let drawn = ropes(&r.viewer.shapes(MOD));
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].0, 0.4, "the edited sag");
}

#[test]
fn a_body_with_the_grapple_and_no_rope_draws_none() {
    let mut r = rig();
    let at = r.presser.position() + glam::Vec3::new(3.0, 0.0, 0.0);
    let hooked = support::spawn(&mut r.server, "patina-e2e-rope:hooked", at);
    // Its anchor, as the grapple's server code would set it.
    let mut public = vec![1u8];
    for x in [1.0f64, 2.0, 3.0] {
        public.extend(x.to_le_bytes());
    }
    let id = patina_manifold::decls::type_id(PUBLIC);
    r.server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(hooked).unwrap();
            let tick = world.tick() as u64;
            let mut bag = world
                .hecs_ref()
                .get::<&mut manifold_engine::DynComponents>(e.0)
                .unwrap();
            bag.set(id, public, tick);
        })
        .unwrap();
    r.hook(5);
    let shown: Vec<Option<[f64; 3]>> = r
        .viewer
        .entities_with(PUBLIC)
        .into_iter()
        .map(|e| r.viewer.component(e, PUBLIC).and_then(|b| anchor_of(&b)))
        .collect();
    assert_eq!(
        shown.len(),
        3,
        "the observer sees its own body, the presser's and the thing: {shown:?}"
    );
    assert!(
        shown.contains(&Some([1.0, 2.0, 3.0])),
        "and the thing's anchor: {shown:?}"
    );
    r.viewer.frame(DT);
    assert_eq!(
        ropes(&r.viewer.shapes(MOD)).len(),
        1,
        "only the body with the rope draws one"
    );
}

#[test]
fn the_server_runs_no_client_code() {
    let mut r = rig();
    r.hook(5);
    r.viewer.frame(DT);
    r.presser.frame(DT);
    let rows: Vec<String> = r
        .server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .entries(Some(MOD))
                .iter()
                .map(|e| e.name.to_string())
                .collect()
        })
        .unwrap();
    eprintln!("the server's entries for the grapple: {rows:?}");
    assert!(!rows.is_empty(), "the server ran the grapple's own code");
    assert!(
        rows.iter().all(|n| !n.contains("frame")),
        "and none of its client code: {rows:?}"
    );
    assert!(
        r.viewer.frame_stats().systems_run > 0,
        "while the observer ran it"
    );
}

/// An edit to the rope's `on frame` reaches every machine's copy: the mod keeps its
/// one frame system, so the frame walk's order holds (D2 bites only a mod that
/// gains or drops its frame system, below).
#[test]
fn an_edit_to_on_frame_reaches_every_machine() {
    let mut r = rig();
    r.hook(5);
    r.viewer.frame(DT);
    assert_eq!(ropes(&r.viewer.shapes(MOD)).len(), 1);
    let rope = r.session.file("grapple_rope.pta");
    let edited = rope.replace(
        "draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
        "draw.line(from: entity.socket(@base:hand_r), to: point)",
    );
    assert_ne!(edited, rope);
    r.session
        .save("grapple_rope.pta", &edited)
        .expect("the edit compiles");
    support::reload::staged(&mut r.server);
    // The reload ends the pull (and its anchor) with the old code: let go, wait out
    // the grapple's 1 s recharge, then hook again with the new.
    r.step(60);
    r.hook(5);
    eprintln!(
        "reloads: presser {:?}, observer {:?}",
        r.presser.code_reloads(),
        r.viewer.code_reloads()
    );
    assert!(
        r.presser
            .code_reloads()
            .iter()
            .any(|(m, ok)| m == MOD && ok.is_ok()),
        "the presser's copy reloaded"
    );
    // The observer draws the edit. (The presser's machine after the reload: see
    // `the_pressers_drawing_after_a_reload`.)
    r.viewer.frame(DT);
    let shapes = r.viewer.shapes(MOD);
    assert!(ropes(&shapes).is_empty(), "no rope after the edit");
    assert!(
        shapes
            .iter()
            .any(|s| matches!(s.shape, FrameShape::Line { .. })),
        "a line instead: {shapes:?}"
    );
}

/// The presser's own drawing after the edit: its machine runs the new code and draws
/// the line to the anchor of its second press. (Until D5, the harness's presser, which
/// doesn't predict movement, never ended a predicted motion or took the server's
/// `ActiveMotion`: the second press replaced the pull still open on its machine and
/// the grapple's `motion.ended` reaction cleared the anchor there. The reload was
/// incidental.)
#[test]
fn the_pressers_drawing_after_a_reload() {
    let mut r = rig();
    r.hook(5);
    let rope = r.session.file("grapple_rope.pta");
    let edited = rope.replace(
        "draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
        "draw.line(from: entity.socket(@base:hand_r), to: point)",
    );
    r.session
        .save("grapple_rope.pta", &edited)
        .expect("the edit compiles");
    support::reload::staged(&mut r.server);
    r.step(60);
    r.hook(5);
    assert!(r.anchor().is_some(), "the presser shows the anchor");
    r.presser.frame(DT);
    let shapes = r.presser.shapes(MOD);
    assert!(
        shapes
            .iter()
            .any(|s| matches!(s.shape, FrameShape::Line { .. })),
        "a line on the presser's machine: {shapes:?}"
    );
}

/// The rope's component with no `on frame` yet: the mod has no frame system.
/// A live edit that adds a setting to the rope (a client component's settings, a
/// component the presser's machine holds) reloads the presser's copy too: its code
/// follows the components the reload message migrated (client-code-follows spec).
/// Before, the presser's copy refused "needs a restart to apply: its components
/// changed" and kept drawing the old rope until a restart (play kit rung 14).
#[test]
fn an_edit_that_adds_a_setting_reloads_the_pressers_copy() {
    let mut r = rig();
    r.hook(5);
    let rope = r.session.file("grapple_rope.pta");
    let edited = rope
        .replace(
            "let sag = 0.15",
            "let sag = 0.15
    let thickness = 5.0",
        )
        .replace(
            "draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
            "draw.line(from: entity.socket(@base:hand_r), to: point, width: thickness)",
        );
    assert_ne!(edited, rope);
    r.session
        .save("grapple_rope.pta", &edited)
        .expect("the edit compiles");
    support::reload::staged(&mut r.server);
    r.step(60);
    r.hook(5);
    let reloads = r.presser.code_reloads().to_vec();
    assert!(
        reloads.iter().any(|(m, ok)| m == MOD && ok.is_ok()),
        "the presser's copy reloaded: {reloads:?}"
    );
    r.presser.frame(DT);
    let shapes = r.presser.shapes(MOD);
    assert!(
        shapes
            .iter()
            .any(|s| matches!(s.shape, FrameShape::Line { .. })),
        "the presser draws the edit's line: {shapes:?}"
    );
}

/// A live edit that adds a var beside the rope's own (a client component's vars are
/// each machine's own: a client-only part) reloads the presser's copy: its machine
/// migrates that part itself, with the schema-only plan, since the server holds no
/// values of it (client-code-follows spec). (A rope's first var adds the part
/// itself, a new component, which needs a restart on the server too.)
#[test]
fn an_edit_that_adds_a_client_var_reloads_the_pressers_copy() {
    let rope = example_rope()
        .replace(
            "let sag = 0.15",
            "let sag = 0.15
    var drawn = 0",
        )
        .replace(
            "draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
            "drawn += 1
            draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
        );
    let mut r = rig_with(&rope, &[], &[]);
    r.hook(5);
    let edited = rope
        .replace(
            "var drawn = 0",
            "var drawn = 0
    var shown = 0",
        )
        .replace(
            "drawn += 1
            draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
            "drawn += 1
            shown += 1
            draw.line(from: entity.socket(@base:hand_r), to: point)",
        );
    assert_ne!(edited, rope);
    r.session
        .save("grapple_rope.pta", &edited)
        .expect("the edit compiles");
    support::reload::staged(&mut r.server);
    r.step(60);
    r.hook(5);
    let reloads = r.presser.code_reloads().to_vec();
    assert!(
        reloads.iter().any(|(m, ok)| m == MOD && ok.is_ok()),
        "the presser's copy reloaded: {reloads:?}; the server: {:#?}",
        r.server.warnings()
    );
    r.presser.frame(DT);
    let shapes = r.presser.shapes(MOD);
    assert!(
        shapes
            .iter()
            .any(|s| matches!(s.shape, FrameShape::Line { .. })),
        "the presser draws the edit's line: {shapes:?}"
    );
}

/// A live edit that gives the rope its first var adds a client-only part, a new
/// component that never travels: the server leaves it to the clients, and the
/// presser's machine registers it, adds it to its rope, and reloads (live state
/// migration, added components). It needed a restart: "a component was added".
#[test]
fn an_edit_that_gives_the_rope_its_first_var_reloads_the_pressers_copy() {
    let mut r = rig();
    r.hook(5);
    let rope = r.session.file("grapple_rope.pta");
    let edited = rope
        .replace(
            "let sag = 0.15",
            "let sag = 0.15
    var drawn = 0",
        )
        .replace(
            "draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)",
            "drawn += 1
            draw.line(from: entity.socket(@base:hand_r), to: point)",
        );
    assert_ne!(edited, rope);
    r.session
        .save("grapple_rope.pta", &edited)
        .expect("the edit compiles");
    support::reload::staged(&mut r.server);
    r.step(60);
    r.hook(5);
    let reloads = r.presser.code_reloads().to_vec();
    assert!(
        reloads.iter().any(|(m, ok)| m == MOD && ok.is_ok()),
        "the presser's copy reloaded: {reloads:?}; the server: {:#?}",
        r.server.warnings()
    );
    r.presser.frame(DT);
    let shapes = r.presser.shapes(MOD);
    assert!(
        shapes
            .iter()
            .any(|s| matches!(s.shape, FrameShape::Line { .. })),
        "the presser draws the edit's line: {shapes:?}"
    );
}

/// A live edit that gives the grapple its first `sync(owner)` var adds a replicated
/// part, `grapple--owner`: the server files it under the next wire handle past the
/// session's highest, joins it to the player's body, and the reload message names
/// the handle, so the owner's machine decodes the part as it arrives, and both
/// machines' code reloads (live-added replicated components spec). It needed a
/// restart: "new replicated components need a restart".
#[test]
fn an_edit_that_adds_an_owner_var_reaches_the_owners_machine() {
    let mut r = rig();
    r.hook(5);
    let grapple = r.session.file("grapple.pta");
    let edited = grapple
        .replace(
            "sync var anchor: Vec3? = none",
            "sync var anchor: Vec3? = none
    sync(owner) var hooks = 0",
        )
        .replace(
            "        recharge.start_for(entity)
",
            "        recharge.start_for(entity)
        hooks += 1
",
        );
    assert_ne!(edited, grapple);
    r.session
        .save("grapple.pta", &edited)
        .expect("the edit compiles");
    support::reload::staged(&mut r.server);
    r.step(60);
    r.hook(5);
    r.step(10);
    let reloads = r.presser.code_reloads().to_vec();
    assert!(
        reloads.iter().any(|(m, ok)| m == MOD && ok.is_ok()),
        "the presser's copy reloaded: {reloads:?}; the server: {:#?}",
        r.server.warnings()
    );
    let watched = r.viewer.code_reloads().to_vec();
    assert!(
        watched.iter().any(|(m, ok)| m == MOD && ok.is_ok()),
        "the observer's copy reloaded: {watched:?}"
    );
    assert!(
        support::presser_part(&r.presser, "patina-grapple:grapple--owner").is_some(),
        "the owner's machine holds the new part"
    );
    // A player who joins after the reload loads the boot-time mods, then the
    // session's reload messages in order: it files the part under the same
    // appended handle the server did (spec §5).
    let key = "patina-grapple:grapple--owner";
    let on_server = r
        .server
        .read_world(move |w| {
            w.resource::<manifold_server_state::replication::ComponentReplicatorRegistry>()
                .handle_of(
                    &manifold_engine::RegistryKey::external("patina-grapple", "grapple--owner")
                        .unwrap(),
                )
                .map(|h| h.0)
        })
        .unwrap()
        .expect("the server filed the part");
    let mut late = r
        .server
        .join_viewer("Latecomer", ViewerOptions { player_model: None })
        .expect("a player joins after the reload");
    r.server
        .step_with_viewers(&mut [&mut r.presser], &mut [&mut r.viewer, &mut late], 60)
        .unwrap();
    let late_handle = manifold_client_state::replication_apply::dyn_types(late.world())
        .into_iter()
        .find(|(_, ty)| *ty == manifold_engine::type_id_hash(key))
        .map(|(h, _)| h.0);
    assert_eq!(
        late_handle,
        Some(on_server),
        "the joiner's handle is the server's"
    );
    // A body spawned after the reload carries the new part too: the templates
    // gained it (gap 1), not only the entities resident at the reload.
    let mut second = r
        .server
        .join_presser(
            "Second",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a second player joins after the reload");
    r.server
        .step_with_viewers(
            &mut [&mut r.presser, &mut second],
            &mut [&mut r.viewer, &mut late],
            60,
        )
        .unwrap();
    assert!(
        support::presser_part(&second, key).is_some(),
        "a body spawned after the reload holds the part"
    );
}

/// The live reload audit (2026-12-02): each kind of edit a creator makes, applied
/// live on a fresh session, and what the server and each client did with it. Not a
/// gate: run with `--ignored --nocapture` and read the `AUDIT|` lines.
#[test]
#[ignore]
fn reload_audit() {
    // (case, file, edits: (from, to); an empty `from` writes `to` as a new file)
    type Edit = (&'static str, &'static str);
    let cases: Vec<(&str, &str, Vec<Edit>)> = vec![
        (
            "handler body changed",
            "grapple.pta",
            vec![("make_noise(loudness: 24)", "make_noise(loudness: 30)")],
        ),
        (
            "setting default changed",
            "grapple.pta",
            vec![("let range = 30m", "let range = 35m")],
        ),
        (
            "new handler",
            "grapple.pta",
            vec![(
                "    predicted on entity.motion.ended {",
                "    predicted on press(@patina-grapple:spot) {\n        anchor = none\n    }\n\n    predicted on entity.motion.ended {",
            )],
        ),
        (
            "new setting",
            "grapple.pta",
            vec![("let speed = 18m/s", "let speed = 18m/s\n    let bonus = 2m")],
        ),
        (
            "new server var",
            "grapple.pta",
            vec![
                (
                    "    sync var anchor",
                    "    var pulls = 0\n    sync var anchor",
                ),
                (
                    "        recharge.start_for(entity)\n",
                    "        recharge.start_for(entity)\n        server { pulls += 1 }\n",
                ),
            ],
        ),
        (
            "new sync var",
            "grapple.pta",
            vec![
                (
                    "    sync var anchor",
                    "    sync var hooks_seen = 0\n    sync var anchor",
                ),
                (
                    "        recharge.start_for(entity)\n",
                    "        recharge.start_for(entity)\n        hooks_seen += 1\n",
                ),
            ],
        ),
        (
            "first sync(owner) var",
            "grapple.pta",
            vec![
                (
                    "    sync var anchor",
                    "    sync(owner) var hooks = 0\n    sync var anchor",
                ),
                (
                    "        recharge.start_for(entity)\n",
                    "        recharge.start_for(entity)\n        hooks += 1\n",
                ),
            ],
        ),
        (
            "var type changed",
            "spotter.pta",
            vec![
                ("sync var spotted = 0\n", "sync var spotted = 0.0\n"),
                ("spotted += 1\n", "spotted += 1.0\n"),
            ],
        ),
        (
            "var removed",
            "spotter.pta",
            vec![
                ("    sync var last_distance = 0m\n", ""),
                ("        last_distance = hit.distance\n", ""),
            ],
        ),
        (
            "new event + emit",
            "grapple.pta",
            vec![
                (
                    "    sync var anchor",
                    "    event pulled(at: Vec3)\n    sync var anchor",
                ),
                (
                    "        anchor = hit.point\n",
                    "        anchor = hit.point\n        server { emit pulled(at: hit.point) }\n",
                ),
            ],
        ),
        (
            "new sync event + emit",
            "grapple.pta",
            vec![
                (
                    "    sync var anchor",
                    "    sync event pulled(at: Vec3)\n    sync var anchor",
                ),
                (
                    "        anchor = hit.point\n",
                    "        anchor = hit.point\n        server { emit pulled(at: hit.point) }\n",
                ),
            ],
        ),
        (
            "new pub event",
            "grapple.pta",
            vec![
                (
                    "    sync var anchor",
                    "    pub event pulled(at: Vec3)\n    sync var anchor",
                ),
                (
                    "        anchor = hit.point\n",
                    "        anchor = hit.point\n        server { emit pulled(at: hit.point) }\n",
                ),
            ],
        ),
        (
            "new timer",
            "grapple.pta",
            vec![(
                "    predicted on entity.motion.ended {",
                "    on every 2s {\n        let tick = 1\n    }\n\n    predicted on entity.motion.ended {",
            )],
        ),
        (
            "new pub fn",
            "grapple.pta",
            vec![(
                "    predicted on entity.motion.ended {",
                "    pub fn reach() -> distance {\n        return range\n    }\n\n    predicted on entity.motion.ended {",
            )],
        ),
        (
            "new needs",
            "grapple.pta",
            vec![(
                "    needs recharge: Cooldown",
                "    needs recharge: Cooldown\n    needs spot: Spotter",
            )],
        ),
        (
            "rope's first client var",
            "grapple_rope.pta",
            vec![
                ("let sag = 0.15", "let sag = 0.15\n    var drawn = 0"),
                (
                    "            draw.rope(",
                    "            drawn += 1\n            draw.rope(",
                ),
            ],
        ),
        (
            "new component (new file)",
            "tally.pta",
            vec![("", "component Tally {\n    var n = 0\n}\n")],
        ),
        (
            "new client component (new file)",
            "glow.pta",
            vec![(
                "",
                "client component Glow {\n    needs grapple: Grapple\n    on frame {\n        let shown = 1\n    }\n}\n",
            )],
        ),
        (
            "new motion struct (new file)",
            "hover.pta",
            vec![(
                "",
                "struct Hover: Motion {\n    up: speed\n\n    fn step(body: Body, input: StepInput) -> Step {\n        return .keep(body.velocity)\n    }\n}\n",
            )],
        ),
        (
            "new enum (new file)",
            "modes.pta",
            vec![("", "enum Mode { calm, angry }\n")],
        ),
        (
            "sync var made sync(owner)",
            "spotter.pta",
            vec![("sync var spotted = 0", "sync(owner) var spotted = 0")],
        ),
        (
            "setting starts being read by predicted code",
            "spotter.pta",
            vec![("within: 20m", "within: reach")],
        ),
        (
            "permission added to mod.toml",
            "grapple.pta",
            vec![("make_noise(loudness: 24)", "make_noise(loudness: 25)")],
        ),
    ];
    // A case's starting point, where it is not the rope rig's: the spotter with a
    // setting only the server reads, for the setting that becomes replicated.
    let spotter_with_setting = "component Spotter {\n    sync var spotted = 0\n    sync var last_distance = 0m\n    let reach = 20m\n\n    predicted on press(@patina-grapple:spot) {\n        let hit = entity.aim.trace(within: 20m, hits: .entities) ?? return\n        spotted += 1\n        last_distance = hit.distance\n    }\n\n    on every 5s {\n        let r = reach\n    }\n}\n";
    for (case, file, edits) in cases {
        let Rig {
            mut session,
            mut server,
            mut presser,
            mut viewer,
            _tmp,
        } = if case == "setting starts being read by predicted code" {
            rig_with(
                &example_rope(),
                &[("spotter.pta", spotter_with_setting)],
                &[],
            )
        } else {
            rig()
        };
        if case == "permission added to mod.toml" {
            let toml = session.read_raw("mod.toml");
            session.write_raw(
                "mod.toml",
                &format!("{toml}\n[permissions]\nuses = [\"message.send\"]\n"),
            );
        }
        let new_file = edits.iter().any(|(from, _)| from.is_empty());
        let mut src = if new_file {
            String::new()
        } else {
            session.file(file)
        };
        let mut missing = None;
        for (from, to) in &edits {
            if from.is_empty() {
                src = to.to_string();
            } else if src.contains(from) {
                src = src.replacen(from, to, 1);
            } else {
                missing = Some(*from);
            }
        }
        if let Some(from) = missing {
            println!("AUDIT|{case}|edit anchor missing: {from:?}|||");
            continue;
        }
        if let Err(errors) = session.save(file, &src) {
            println!(
                "AUDIT|{case}|does not compile: {}|||",
                errors.join(" / ").replace('\n', " ")
            );
            continue;
        }
        let (answer, _) = support::reload::answer(&mut server, MOD, |s| {
            s.step_with_viewers(&mut [&mut presser], &mut [&mut viewer], 1)
                .unwrap();
        });
        server
            .step_with_viewers(&mut [&mut presser], &mut [&mut viewer], 30)
            .unwrap();
        let why: Vec<String> = server
            .warnings()
            .iter()
            .map(|w| w.message.clone())
            .filter(|m| {
                m.contains("needs a restart") || m.contains("code watch") || m.contains("did not")
            })
            .collect();
        let client = |reloads: &[(String, Result<(), String>)]| {
            reloads.iter().rev().find(|(m, _)| m == MOD).map_or(
                "no reload".to_string(),
                |(_, r)| match r {
                    Ok(()) => "reloaded".to_string(),
                    Err(e) => format!("refused: {e}"),
                },
            )
        };
        println!(
            "AUDIT|{case}|{answer:?}|{}|presser: {}|viewer: {}",
            why.join(" / "),
            client(presser.code_reloads()),
            client(viewer.code_reloads())
        );
    }
}

fn rope_without_frame() -> String {
    let rope = example_rope();
    let at = rope.find("    on frame").expect("the rope's `on frame`");
    format!("{}}}\n", &rope[..at])
}

/// A mod with no frame system gains one by a reload (its rope's `on frame`): the
/// observer's frame walk runs it from the next frame (E2).
#[test]
fn a_reload_that_gives_the_mod_its_first_frame_code_draws() {
    let mut r = rig_with(&rope_without_frame(), &[], &[]);
    r.hook(5);
    r.viewer.frame(DT);
    assert!(
        r.viewer.shapes(MOD).is_empty(),
        "no `on frame`, nothing drawn"
    );
    assert_eq!(r.viewer.frame_stats().systems_run, 0, "no frame system");

    r.session
        .save("grapple_rope.pta", &example_rope())
        .expect("the rope's `on frame` compiles");
    support::reload::staged(&mut r.server);
    // The reload ends the pull: let go, wait out the recharge, hook again.
    r.step(60);
    r.hook(5);
    assert!(
        r.viewer
            .code_reloads()
            .iter()
            .any(|(m, ok)| m == MOD && ok.is_ok()),
        "the observer's copy reloaded: {:?}",
        r.viewer.code_reloads()
    );
    r.viewer.frame(DT);
    assert_eq!(
        ropes(&r.viewer.shapes(MOD)).len(),
        1,
        "the new frame system draws the presser's rope"
    );
}

const MINE: &str = "// Marks this machine's own body.
client component Mine {
    needs grapple: Grapple

    on frame {
        if entity == me {
            draw.line(from: entity.socket(@base:hand_r), to: entity.socket(@base:hand_r))
        }
    }
}
";

/// `me`, the player at this machine: of the two bodies the observer sees carrying
/// `Mine`, only its own draws the mark, at its own body.
#[test]
fn me_is_the_player_at_this_machine() {
    let mut r = rig_with(
        &example_rope(),
        &[("mine.pta", MINE)],
        &["patina-grapple:mine"],
    );
    r.step(5);
    let here = r
        .viewer
        .local_player()
        .expect("the observer's body spawned");
    assert_eq!(r.viewer.entities_with("patina-grapple:mine").len(), 2);
    r.viewer.frame(DT);
    let marks: Vec<u64> = r
        .viewer
        .shapes(MOD)
        .iter()
        .filter_map(|s| match &s.shape {
            FrameShape::Line {
                from: FramePoint::Socket { entity, .. },
                ..
            } => Some(*entity),
            _ => None,
        })
        .collect();
    assert_eq!(marks, [here.entity], "one mark, on this machine's body");
}

const COUNT: &str = "// Counts the frames this machine drew each body in.
client component Count {
    needs grapple: Grapple
    var frames = 0

    on frame {
        frames += 1
    }
}
";

/// The `frames` of `Count` on `entity`, as the observer's client-only part holds it
/// (postcard: a zigzag LEB128 `i64`); none when the part isn't there.
fn frames_of(v: &Viewer, entity: u64) -> Option<i64> {
    let bytes = v.component(entity, "patina-grapple:count--client")?;
    let mut n: u64 = 0;
    for (k, b) in bytes.iter().enumerate() {
        n |= u64::from(b & 0x7f) << (7 * k);
        if b & 0x80 == 0 {
            break;
        }
    }
    Some(((n >> 1) as i64) ^ -((n & 1) as i64))
}

/// A client `var` is kept per entity on each machine (E5): the observer counts each
/// body's frames apart; the presser's body leaving its view takes its count, and
/// coming back starts it again.
#[test]
fn a_client_var_is_kept_per_entity() {
    let mut r = rig_with(
        &example_rope(),
        &[("count.pta", COUNT)],
        &["patina-grapple:count"],
    );
    r.step(5);
    let home = r.presser.position();
    for _ in 0..3 {
        r.viewer.frame(DT);
    }
    let bodies = r.viewer.entities_with("patina-grapple:count");
    assert_eq!(bodies.len(), 2);
    for e in &bodies {
        assert_eq!(frames_of(&r.viewer, *e), Some(3), "each body counted apart");
    }

    // The presser leaves the observer's view, then comes back.
    let player = r.presser.player_id().unwrap();
    let body = support::body_of(&mut r.server, player).unwrap();
    support::place(&mut r.server, body, glam::Vec3::new(4_000.0, 40.0, 4_000.0));
    r.step(80);
    let left = r.viewer.entities_with("patina-grapple:count");
    assert_eq!(left.len(), 1, "only the observer's own body is left");
    r.viewer.frame(DT);
    assert_eq!(
        frames_of(&r.viewer, left[0]),
        Some(4),
        "its own count goes on"
    );
    support::place(&mut r.server, body, home);
    r.step(80);
    let back: Vec<u64> = r
        .viewer
        .entities_with("patina-grapple:count")
        .into_iter()
        .filter(|e| *e != left[0])
        .collect();
    assert_eq!(back.len(), 1, "the presser's body is back in view");
    assert_eq!(frames_of(&r.viewer, back[0]), None, "with no count yet");
    r.viewer.frame(DT);
    assert_eq!(
        frames_of(&r.viewer, back[0]),
        Some(1),
        "counting from the start"
    );
}

const OOPS: &str = "// A press of Spot that fails on both machines.
component Oops {
    let divisor = 0
    sync var marks = 0

    predicted on press(@patina-grapple:spot) {
        marks += 6 % divisor
    }
}
";

/// The `frames` of `Count` on the presser's own body, on its machine.
fn presser_frames(p: &Presser) -> Option<i64> {
    let bytes = support::presser_part(p, "patina-grapple:count--client")?;
    let mut n: u64 = 0;
    for (k, b) in bytes.iter().enumerate() {
        n |= u64::from(b & 0x7f) << (7 * k);
        if b & 0x80 == 0 {
            break;
        }
    }
    Some(((n >> 1) as i64) ^ -((n & 1) as i64))
}

/// A client var is untouched by a predicted run that fails on the presser's machine
/// (its instance's memory is reset; the var is the body's, not the memory's).
#[test]
fn a_client_var_is_untouched_by_a_failed_predicted_run() {
    let mut r = rig_with(
        &example_rope(),
        &[("count.pta", COUNT), ("oops.pta", OOPS)],
        &[
            "patina-grapple:count",
            "patina-grapple:oops",
            "patina-grapple:oops--public",
            "patina-grapple:oops--settings",
        ],
    );
    r.step(5);
    for _ in 0..3 {
        r.presser.frame(DT);
    }
    assert_eq!(presser_frames(&r.presser), Some(3), "three frames counted");
    r.presser.press("patina-grapple:spot").unwrap();
    r.step(5);
    let failed = r.presser.local_problems();
    eprintln!("the presser's own failed runs: {failed:?}");
    assert!(
        !failed.is_empty(),
        "the press failed on the presser's machine"
    );
    for _ in 0..2 {
        r.presser.frame(DT);
    }
    assert_eq!(presser_frames(&r.presser), Some(5), "the count went on");
}

const FAULTY: &str = "// Draws a mark on every body; divides by a setting.
client component Faulty {
    needs grapple: Grapple
    let divisor = 1

    on frame {
        let s = 6 % divisor
        draw.line(from: entity.socket(@base:hand_r), to: entity.socket(@base:hand_r))
    }
}
";

/// A fault in one body's `on frame` (`%` by zero, the presser's body with its setting
/// at 0) is a problem in the observer's script log, with its reason and its line; the
/// observer's own body draws its mark (E8, answer 11).
#[test]
fn a_fault_in_on_frame_is_a_problem_in_that_machines_log() {
    let mut r = rig_with(
        &example_rope(),
        &[("faulty.pta", FAULTY)],
        &["patina-grapple:faulty", "patina-grapple:faulty--settings"],
    );
    let player = r.presser.player_id().unwrap();
    let body = support::body_of(&mut r.server, player).unwrap();
    support::set_setting(
        &mut r.server,
        body,
        "patina-grapple:faulty--settings",
        0,
        manifold_engine::dyn_value::DynScalar::I64(0),
    );
    r.step(10);
    r.viewer.frame(DT);
    r.step(1);
    let here = r.viewer.local_player().expect("the observer's body").entity;
    let marks: Vec<u64> = r
        .viewer
        .shapes(MOD)
        .iter()
        .filter_map(|s| match &s.shape {
            FrameShape::Line {
                from: FramePoint::Socket { entity, .. },
                ..
            } => Some(*entity),
            _ => None,
        })
        .collect();
    assert_eq!(
        marks,
        [here],
        "the observer's own body draws; the faulty one doesn't"
    );
    let problems: Vec<String> = r
        .viewer
        .problems()
        .iter()
        .map(|p| format!("{p:?}"))
        .collect();
    eprintln!("the observer's problems: {problems:#?}");
    assert!(
        problems.iter().any(|p| p.contains("Reported")
            && p.contains("by zero")
            && p.contains("path: \"scripts/faulty.pta\", line: 7, column: 17")),
        "the fault, reported at `6 % divisor`: {problems:?}"
    );
}
