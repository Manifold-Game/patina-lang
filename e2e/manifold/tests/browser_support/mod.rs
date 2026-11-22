//! Shared by rung 15's browser tests (`browser_load.rs`, `browser_grapple.rs`,
//! `browser_dev.rs`): the engine tree `e2e/browser/build-bundle.sh` builds, and what a
//! session in the engine's test browser needs beside the grapple: the body every
//! player joins as, and data packs packed by the engine's own packer.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use crate::support::repo;

pub const PACK: &str = "patina-e2e-browser";

/// The engine tree with its web bundle, host and host game mods, built from the
/// linked engine's HEAD.
pub fn web_engine() -> PathBuf {
    let tree = std::env::var_os("PATINA_WEB_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("target/web-engine"));
    let head = std::process::Command::new("git")
        .arg("-C")
        .arg(repo().join("engine"))
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("git");
    let head = String::from_utf8_lossy(&head.stdout).trim().to_string();
    let built = std::fs::read_to_string(tree.join(".engine-rev")).unwrap_or_default();
    assert_eq!(
        built.trim(),
        head,
        "nothing built of the engine at {head} in {}: run e2e/browser/build-bundle.sh",
        tree.display()
    );
    tree
}

fn write(dir: &Path, rel: &str, bytes: impl AsRef<[u8]>) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// The body every player joins as: the engine's own parts, its frame, the engine's
/// fixture stand-in model with its right hand's socket (as the engine's frame probe
/// stages it, `manifold_mod_test::probes`), the grapple and the rope.
pub fn body_pack(dir: &Path) {
    write(
        dir,
        "mod.toml",
        format!(
            "[package]
id = \"{PACK}\"
name = \"{PACK}\"
display_name = \"{PACK}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1

[assets]
dir = \"assets\"

# base-player, the game the grapple builds on, whose player designation this
# replaces (not the host game canary-station, which binds the engine's movement
# role as base-player does); the grapple, whose parts the body carries.
[deps]
base-player = \"^0.1\"
patina-grapple = \"^0.1\"
"
        ),
    );
    write(
        dir,
        &format!("assets/{PACK}/models/standin.glb"),
        manifold_model_fixture_gen::standin().glb,
    );
    write(
        dir,
        &format!("assets/{PACK}/models/standin.model.ron"),
        "(\n    profile_version: 2,\n    scale: 1.0,\n    sockets: {\n        \"hand_r\": (node: \"rightItem\"),\n    },\n)\n",
    );
    write(
        dir,
        "data/player/designate.ron",
        format!("(archetype: \"{PACK}:body\")\n"),
    );
    let parts: String = [
        "patina-grapple:grapple",
        "patina-grapple:grapple--public",
        "patina-grapple:grapple--settings",
        "base:cooldown",
        "base:cooldown--settings",
        "patina-grapple:spotter",
        "patina-grapple:spotter--public",
        "patina-grapple:grapple_rope",
        "patina-grapple:grapple_rope--settings",
    ]
    .iter()
    .map(|p| format!("        \"{p}\": (),\n"))
    .collect();
    write(
        dir,
        "data/archetypes/body.ron",
        format!(
            r#"Archetype(id: "{PACK}:body", persistence: External,
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "{PACK}:frame"),
        "manifold-model:model": (asset: "{PACK}:standin", scale: 1.0, skin: None, tint: None),
{parts}    }})
"#
        ),
    );
    write(
        dir,
        "data/player_bodies/frame.ron",
        format!(
            r#"PlayerBody(id: "{PACK}:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#
        ),
    );
}

/// A data pack's `.mod`, packed by the engine's own data pack packer.
pub fn pack_data(manifest: &Path, out: &Path) {
    let packed = cargo_mod::data_pack::pack(manifest).expect("the data pack packs");
    std::fs::write(out, packed.bytes).unwrap();
}
