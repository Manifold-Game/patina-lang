//! Rung 15, stage 0 (test-only): a compiled Patina mod through the engine's own
//! publish path, with nothing of the path rewritten.
//!
//! `cargo mod publish` (tools/cargo-mod/src/main.rs, `cmd_publish`) builds a Cargo
//! crate, then checks the component's declarations, derives its contract summary,
//! transpiles a browser bundle with the pinned jco, smoke-checks it, proves
//! Wasmtime/jco parity in Chromium, writes `bundle/artifacts.json` and packs the
//! delivery `.mod`. Only the first step needs a Cargo crate, and the tool offers the
//! rest to no other caller (its library half exports none of it). This probe compiles
//! cargo-mod's own modules for those steps, unchanged, by path, and runs them in
//! `cmd_publish`'s order on a component another compiler built: what the engine
//! would offer as a library call (rung 15's E1).
//!
//! ```text
//! probe-publish <mod.toml> <component.wasm> <out.mod>
//! ```
//!
//! It prints each step's time, the sizes, and whether the summary the engine derives
//! says what the Patina build's `contract.toml` says, as one JSON line last.

#![allow(dead_code)]

#[path = "../../../../engine/tools/cargo-mod/src/atomic.rs"]
mod atomic;
#[path = "../../../../engine/tools/cargo-mod/src/declarations.rs"]
mod declarations;
#[path = "../../../../engine/tools/cargo-mod/src/manifest.rs"]
mod manifest;
#[path = "../../../../engine/tools/cargo-mod/src/pack.rs"]
mod pack;
#[path = "../../../../engine/tools/cargo-mod/src/parity.rs"]
mod parity;
#[path = "../../../../engine/tools/cargo-mod/src/parity_client.rs"]
mod parity_client;
#[path = "../../../../engine/tools/cargo-mod/src/provenance.rs"]
mod provenance;
#[path = "../../../../engine/tools/cargo-mod/src/publish.rs"]
mod publish;
#[path = "../../../../engine/tools/cargo-mod/src/sdk.rs"]
mod sdk;
#[path = "../../../../engine/tools/cargo-mod/src/summary.rs"]
mod summary;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use manifold_modloader::ContractSummary;
use manifold_modloader::contract::ModWorld;

fn ms(since: Instant) -> u128 {
    since.elapsed().as_millis()
}

fn main() -> Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [manifest_path, component_wasm, out_path] = args.as_slice() else {
        anyhow::bail!("usage: probe-publish <mod.toml> <component.wasm> <out.mod>");
    };
    let manifest_dir = manifest_path
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let started = Instant::now();

    // `build_component`, after its cargo build: the manifest and its SDK field
    // (`check_sdk_field`), then steps 4 and 5.
    let mod_manifest = manifest::ModManifest::load(manifest_path)?;
    sdk::check_manifest(&mod_manifest.package.id, Some(&mod_manifest.package.sdk))?;
    let t = Instant::now();
    let declarations = declarations::check(manifest_path, component_wasm)?;
    let declarations_ms = ms(t);
    let t = Instant::now();
    let summary = summary::summarize(
        &mod_manifest.package.id,
        ModWorld::GameModule,
        component_wasm,
        declarations.as_deref(),
    )?;
    let summary_ms = ms(t);

    // What the Patina build wrote beside the component, against the engine's own
    // derivation (the build leaves out the two hashes, `patina-manifold`'s
    // `package::contract_toml`).
    let patina_contract = std::fs::read_to_string(manifest_dir.join("contract.toml"))
        .context("reading the Patina build's contract.toml")?;
    let patina_summary = ContractSummary::from_toml(&patina_contract)
        .map_err(|e| anyhow::anyhow!("the Patina build's contract.toml: {e}"))?;
    let mut unhashed = summary.clone();
    unhashed.component_sha256 = None;
    unhashed.declarations_sha256 = None;
    let contract_agrees = patina_summary == unhashed;
    if !contract_agrees {
        println!(
            "probe: the engine's summary differs from the Patina build's:\n--- engine\n{}\n--- patina\n{}",
            unhashed.to_toml(),
            patina_contract
        );
    }

    // `cmd_publish`, from its entry name to the archive.
    let entry = {
        let stem = component_wasm
            .file_stem()
            .and_then(|s| s.to_str())
            .context("component wasm filename not UTF-8")?;
        format!("{stem}.js")
    };
    let bundle_tmp = tempfile::Builder::new()
        .prefix(&format!("cargo-mod-bundle-{}-", mod_manifest.package.id))
        .tempdir()
        .context("creating bundle temp dir")?;
    let bundle_dir = bundle_tmp.path().to_path_buf();
    let t = Instant::now();
    publish::transpile_bundle(component_wasm, &bundle_dir)?;
    publish::smoke_check_bundle(&bundle_dir, &entry)?;
    let transpile_ms = ms(t);

    let t = Instant::now();
    let component_bytes = std::fs::read(component_wasm).context("reading parity component")?;
    let parity = parity::run_publish_gate(
        component_wasm,
        manifest_path,
        &bundle_dir,
        &entry,
        publish::sha256_hex(&component_bytes),
        publish::jco_pin(),
    )?;
    let parity_ms = ms(t);
    println!(
        "probe: parity PASS — {} cases ({} server, {} client)",
        parity.matched_cases, parity.server_cases, parity.client_cases
    );
    let receipt = serde_json::to_value(&parity)?;

    let t = Instant::now();
    let summary_toml = summary.to_toml();
    let index = publish::build_artifacts_index(
        component_wasm,
        &bundle_dir,
        &entry,
        Some(parity),
        Some(summary),
    )?;
    let index_json = serde_json::to_string_pretty(&index).context("serializing artifacts.json")?;
    let tmp_out = atomic::temp_beside(out_path);
    pack::pack(
        &mod_manifest,
        manifest_path,
        component_wasm,
        &tmp_out,
        &summary_toml,
        None,
        Some(pack::BundleInput {
            dir: &bundle_dir,
            index_json: &index_json,
        }),
    )
    .inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp_out);
    })
    .context("packing delivery .mod archive")?;
    atomic::publish(&tmp_out, out_path).context("finalizing .mod (rename)")?;
    let pack_ms = ms(t);

    // What a server sends a browser for it (`mod_delivery::build_delivery_map`).
    let archive = std::fs::read(out_path)?;
    let browser = manifold_mod_archive::browser_delivery_artifact(&archive)
        .map_err(|e| anyhow::anyhow!("the server's browser artifact: {e}"))?;

    let bundle_bytes: u64 = index.bundle_files.iter().map(|f| f.size).sum();
    let core_wasm: Vec<serde_json::Value> = index
        .bundle_files
        .iter()
        .filter(|f| f.path.ends_with(".wasm"))
        .map(|f| serde_json::json!({ "path": f.path, "size": f.size }))
        .collect();
    let entry_js = index
        .bundle_files
        .iter()
        .find(|f| f.path == entry)
        .map(|f| f.size);
    println!(
        "PROBE {}",
        serde_json::json!({
            "mod": mod_manifest.package.id,
            "component": component_bytes.len(),
            "mod_archive": archive.len(),
            "browser_artifact": browser.len(),
            "bundle_files": index.bundle_files.len(),
            "bundle_bytes": bundle_bytes,
            "bundle_core_wasm": core_wasm,
            "bundle_entry_js": entry_js,
            "contract_agrees": contract_agrees,
            "parity": receipt,
            "ms": {
                "declarations": declarations_ms,
                "summary": summary_ms,
                "transpile": transpile_ms,
                "parity": parity_ms,
                "pack": pack_ms,
                "total": ms(started),
            },
        })
    );
    Ok(())
}
