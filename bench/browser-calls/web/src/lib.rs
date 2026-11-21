//! Patina's call bench in the browser: canary-web's game (canary-station on
//! test-world, the engine's test game) with the bench's Patina mods baked after it, so
//! browser singleplayer folds them and runs them in its server worker, as a native
//! host runs the same set.

#![cfg(target_arch = "wasm32")]

use manifold_host_web::{BundledModSource, WebGame};
use wasm_bindgen::prelude::*;

// `PATINA_MODULES`, from build.rs.
include!(concat!(env!("OUT_DIR"), "/patina_modules.rs"));

static GAME: WebGame = WebGame {
    module: Some(BundledModSource::baked(
        canary_bundle::CANARY_STATION.manifest_toml,
        match canary_bundle::CANARY_STATION.wasm_bytes {
            Some(bytes) => bytes,
            None => panic!("canary-station has code"),
        },
        canary_bundle::CANARY_STATION.assets_zip,
    )),
    client_manifest: manifold_client_state::client_manifest::linked,
    client_bridged_specs: Vec::new,
    guest_write_probe: Some(canary_bundle::GUEST_WRITE_PROBE),
    headless_reference_block: Some(canary_bundle::REFERENCE_BLOCK),
    client_frame_probe: None,
    extra_modules: EXTRA_MODULES,
    platform: None,
    tick_rate_hz: manifold_host_web::WorldDefaults::ENGINE.tick_rate_hz,
};

const CANARY_EXTRAS: usize = canary_bundle::MODULES.len() - 1;

/// canary-bundle's modules after canary-station, then the bench's.
const EXTRA_MODULES: &[BundledModSource] =
    &extra_sources::<{ CANARY_EXTRAS + PATINA_MODULES.len() }>();

const fn extra_sources<const N: usize>() -> [BundledModSource; N] {
    const fn source(m: canary_bundle::Module) -> BundledModSource {
        BundledModSource::from_parts(m.manifest_toml, m.wasm_bytes, m.assets_zip)
    }
    let mut out = [source(canary_bundle::TEST_WORLD); N];
    let mut i = 0;
    while i < CANARY_EXTRAS {
        out[i] = source(canary_bundle::MODULES[i + 1]);
        i += 1;
    }
    let mut j = 0;
    while j < PATINA_MODULES.len() {
        out[CANARY_EXTRAS + j] = PATINA_MODULES[j];
        j += 1;
    }
    out
}

#[wasm_bindgen(start)]
fn start() {
    manifold_host_web::install_game(&GAME);
}
