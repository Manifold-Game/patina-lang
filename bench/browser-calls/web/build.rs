//! Bakes the call bench's Patina mods beside the engine's test game, and transpiles
//! every baked component with jco, as canary-web's build script does for its own.
//!
//! `PATINA_CALLS_DIR` names a folder holding the built mods (`patina-callee` and the
//! six callers, each its `mod.toml`, its component and its `data/`). For each:
//!
//! 1. its `data/` packed as a baked module's archive (`manifold_bundle_build::
//!    pack_content_zip`, what every bundle crate bakes), and its component copied to
//!    `OUT_DIR`;
//! 2. `OUT_DIR/patina_modules.rs`: `PATINA_MODULES`, a `BundledModSource` each, in
//!    the order the callers need (the callee first).
//!
//! Then every baked component (canary-bundle's and these) is transpiled into
//! `OUT_DIR/generated` with the engine's pinned jco (`tools/jco-version`) and the
//! contract's `--map` arguments, which `e2e/build.sh` copies next to the page.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The bench's mods, in load order.
const MODS: [&str; 7] = [
    "patina-callee",
    "patina-calls-store",
    "patina-calls-answer",
    "patina-calls-none",
    "patina-calls-trait-store",
    "patina-calls-trait-answer",
    "patina-calls-trait-none",
];

fn main() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir
        .ancestors()
        .nth(3)
        .expect("tools/test-games/patina-calls-web sits three levels below the repo root");
    println!("cargo:rerun-if-env-changed=PATINA_CALLS_DIR");
    println!("cargo:rerun-if-changed=build.rs");
    let calls = PathBuf::from(
        std::env::var("PATINA_CALLS_DIR")
            .expect("PATINA_CALLS_DIR names the built call-bench mods"),
    );

    let jco_pin = std::fs::read_to_string(repo_root.join("tools/jco-version"))
        .expect("read tools/jco-version")
        .trim()
        .to_string();
    let generated_dir = out_dir.join("generated");
    let _ = std::fs::remove_dir_all(&generated_dir);
    std::fs::create_dir_all(&generated_dir).expect("create OUT_DIR/generated");

    for module in canary_bundle::MODULES {
        if package_value(module.manifest_toml, "kind").as_deref() == Some("client-plugin") {
            continue;
        }
        if let Some(wasm) = module.wasm_bytes {
            transpile(
                &package_value(module.manifest_toml, "id").unwrap(),
                wasm,
                &out_dir,
                &generated_dir,
                &jco_pin,
            );
        }
    }

    let mut generated = format!(
        "/// The call bench's mods, baked (build.rs).\npub const PATINA_MODULES: [BundledModSource; {}] = [\n",
        MODS.len()
    );
    for id in MODS {
        let dir = calls.join(id);
        let manifest_path = dir.join("mod.toml");
        let manifest = std::fs::read_to_string(&manifest_path)
            .unwrap_or_else(|e| panic!("{}: {e}", manifest_path.display()));
        let wasm_name = package_value(&manifest, "wasm").expect("a Patina mod names its component");
        let wasm = std::fs::read(dir.join(&wasm_name))
            .unwrap_or_else(|e| panic!("{id}'s component {wasm_name}: {e}: build the mods first"));
        println!("cargo:rerun-if-changed={}", dir.join(&wasm_name).display());
        println!("cargo:rerun-if-changed={}", manifest_path.display());
        let zip = format!("{id}-assets.zip");
        manifold_bundle_build::pack_content_zip(&dir, &out_dir.join(&zip));
        transpile(id, &wasm, &out_dir, &generated_dir, &jco_pin);
        generated.push_str(&format!(
            "    BundledModSource::baked(include_str!({manifest:?}), \
             include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{id}.component.wasm\")), \
             include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{zip}\"))),\n",
            manifest = manifest_path.display().to_string(),
        ));
    }
    generated.push_str("];\n");
    std::fs::write(out_dir.join("patina_modules.rs"), generated).expect("write patina_modules.rs");
}

/// jco-transpile one component into `generated_dir`, as canary-web's build does.
fn transpile(mod_id: &str, wasm: &[u8], out_dir: &Path, generated_dir: &Path, jco_pin: &str) {
    let component_path = out_dir.join(format!("{mod_id}.component.wasm"));
    std::fs::write(&component_path, wasm).expect("write the component to OUT_DIR");
    let map_args = manifold_contract::component::jco_map_args(wasm)
        .unwrap_or_else(|e| panic!("read {mod_id}'s component imports for jco --map: {e}"));
    let status = Command::new("npx")
        .args([
            "--yes",
            &format!("@bytecodealliance/jco@{jco_pin}"),
            "transpile",
        ])
        .arg(&component_path)
        .args(["--instantiation", "async", "--no-nodejs-compat"])
        .args(&map_args)
        .arg("-o")
        .arg(generated_dir)
        .status()
        .unwrap_or_else(|e| panic!("npx runs jco: {e}"));
    assert!(
        status.success(),
        "jco transpile of {mod_id} failed ({status})"
    );
}

/// A `[package]` value of `manifest`, unquoted.
fn package_value(manifest: &str, key: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if in_package {
            if let Some(value) = line.strip_prefix(key) {
                if let Some(value) = value.trim_start().strip_prefix('=') {
                    return Some(value.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    None
}
