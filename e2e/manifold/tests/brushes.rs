//! Rung 16, stage 5: compiled Patina brushes through Enki, the world editor, on the
//! linked engine (the slice). The brush mod is `strata.pta` from the examples with
//! three brushes of the test's own (`enki_support`); Enki is the `enki` link's,
//! built with the engine's cargo-mod. A stroke is sent as Enki's client half sends
//! one, on its `brush` channel, and Enki's replies are read as the player's client
//! receives them (engine E4).
//!
//! - A stroke commits as one transaction and undoes in one step.
//! - The preview is the result: Enki's own brush run over the client's copy of the
//!   mod (its kernel), at the stroke's seed, writes what the server committed.
//! - A fault in a brush's code refuses the stroke with its file and line.
//! - A call past its grant refuses the stroke (`over-grant`, engine E1), and the
//!   brush's next stroke still runs.
//! - The driver wrote the mod's `[[extends]]`.

mod enki_support;
mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use enki::brushes::{BrushHost, BrushRun, Called, Catalogue, StrokeBlocks};
use enki::protocol::{ScriptReject, ScriptReply};
use enki_brush_api::{OptionValue, OptionValues};
use enki_support::{MOD, PLAYERS, brush_ref, rig};
use manifold_mod_substrate::extensions::InvokeError;
use manifold_wasm_host::WasmtimeOrchestratorLoad;

/// The band `strata.pta` writes at height `y`: its bands, three blocks thick.
fn band(y: i32) -> &'static str {
    ["base:stone", "base:sandstone", "base:red_sandstone"][y.div_euclid(3).rem_euclid(3) as usize]
}

fn floor() -> String {
    format!("{PLAYERS}:floor")
}

/// The box around a sphere dab of radius `r` at `at`, one cell beyond it.
fn around(at: [i32; 3], r: i32) -> ([i32; 3], [i32; 3]) {
    (
        [at[0] - r - 1, at[1] - r - 1, at[2] - r - 1],
        [at[0] + r + 1, at[1] + r + 1, at[2] + r + 1],
    )
}

/// The places whose block differs between two reads of one box.
fn changed(
    before: &[([i32; 3], String)],
    after: &[([i32; 3], String)],
) -> BTreeMap<[i32; 3], String> {
    before
        .iter()
        .zip(after)
        .filter(|(b, a)| b.1 != a.1)
        .map(|(_, a)| (a.0, a.1.clone()))
        .collect()
}

#[test]
fn the_driver_writes_the_mods_extends() {
    let tmp = tempfile::tempdir().unwrap();
    let blocks = tmp.path().join(enki_support::BLOCKS);
    enki_support::blocks_pack(&blocks);
    let dir = tmp.path().join(MOD);
    enki_support::brush_mod(&dir, &blocks);
    let manifest = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
    assert!(
        manifest.ends_with(&format!(
            "{}\n[[extends]]\npoint = \"enki:brush\"\nversion = \"^1.1\"\n{}\n",
            patina::driver::EXTENDS_BEGIN,
            patina::driver::EXTENDS_END
        )),
        "{manifest}"
    );
}

#[test]
fn strata_through_enki_commits_once_and_undoes_once() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 3);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    // Its options' defaults: the three bands, three blocks thick.
    let reply = rig.stroke(1, "strata", at, 3, 42, OptionValues(Vec::new()));
    let ScriptReply::Committed { changed: n, .. } = reply else {
        panic!("strata's stroke commits: {reply:?}")
    };
    let after = rig.cells(min, max);
    let painted = changed(&before, &after);
    assert!(!painted.is_empty());
    assert_eq!(painted.len() as u64, n, "Enki says what changed");
    for (at, block) in &painted {
        assert_eq!(block, band(at[1]), "a band by its height at {at:?}");
        let was = &before.iter().find(|(p, _)| p == at).unwrap().1;
        assert_eq!(*was, floor(), "air is left: none at {at:?}");
    }
    // One transaction.
    assert_eq!(rig.commits().len(), commits + 1, "{:?}", rig.commits());
    // One undo takes all of it back.
    rig.undo();
    assert_eq!(rig.cells(min, max), before);
}

/// Enki's client half's brush host: the blocks of the world before the stroke, and
/// the client's own kernel of the brush mod.
struct ClientHost<'h> {
    chunks: BTreeMap<[i32; 3], Option<Vec<u32>>>,
    model: Arc<manifold_block_model::BlockModel>,
    hub: &'h manifold_wasm_host_core::extensions::ExtensionsHub,
}

impl BrushHost for ClientHost<'_> {
    fn chunk(&mut self, chunk: [i32; 3]) -> Option<Vec<u32>> {
        self.chunks.get(&chunk).cloned().flatten()
    }

    fn value_type(&mut self, value: u32) -> Option<u32> {
        enki::block_type(&self.model, value)
    }

    fn placed_value(
        &mut self,
        _state: &str,
        _turn: manifold_block_model::Orientation,
    ) -> Option<u32> {
        None
    }

    fn invoke(&mut self, mod_id: &str, entry: &str, input: &[u8]) -> Result<Vec<u8>, InvokeError> {
        self.hub
            .invoke("enki", mod_id, enki_brush_api::wire::POINT, entry, input)
            .map_err(|e| InvokeError::Refused(format!("{e:?}")))
    }
}

#[test]
fn the_preview_is_the_result_at_the_strokes_seed() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 3);
    let registry = rig.registry();
    let model = Arc::clone(registry.model().expect("the block values are fixed"));
    // The world before the stroke, as the client holds it.
    let edge = manifold_world::chunk::CHUNK_SIZE as i32;
    let mut chunks = BTreeMap::new();
    for cx in min[0].div_euclid(edge) - 1..=max[0].div_euclid(edge) + 1 {
        for cy in min[1].div_euclid(edge) - 1..=max[1].div_euclid(edge) + 1 {
            for cz in min[2].div_euclid(edge) - 1..=max[2].div_euclid(edge) + 1 {
                chunks.insert([cx, cy, cz], rig.chunk_values([cx, cy, cz]));
            }
        }
    }
    let before = rig.cells(min, max);
    let reply = rig.stroke(1, "speckle", at, 3, 1234, OptionValues(Vec::new()));
    assert!(
        matches!(reply, ScriptReply::Committed { .. }),
        "speckle's stroke commits: {reply:?}"
    );
    let result = changed(&before, &rig.cells(min, max));
    assert!(!result.is_empty());

    // The client's copy of the session's mods, as the native host loads it.
    let dev = manifold_modloader::dev_mods::DevModDirs::new(rig.dirs.clone(), None)
        .load()
        .unwrap();
    let empty = tempfile::tempdir().unwrap();
    let local = manifold_wasm_host::resolve_local_modules(
        &[],
        empty.path(),
        &dev,
        &manifold_modloader::PreviewOptIn::none(),
        &manifold_modloader::ConsentPolicy::ApprovedByInstall,
    )
    .unwrap();
    let wasm = manifold_wasm_host::WasmHostEngine::new().unwrap();
    let client_mods = tempfile::tempdir().unwrap();
    let engine = rig.server.engine();
    let orch = manifold_wasm_host::ModOrchestrator::load_client_set(
        &wasm,
        &local.set,
        client_mods.path(),
        manifold_client_state::bridged_specs::combined_client_bridged_registry(engine),
        engine.bridged_component_registry(),
        None,
    )
    .expect("the client side loads");
    let hub = orch
        .extensions
        .as_ref()
        .expect("the client's extension hub");
    let providers = hub
        .providers(enki_brush_api::wire::POINT)
        .into_iter()
        .map(|p| manifold_mod_substrate::extensions::ProviderInfo {
            mod_id: p.mod_id.clone(),
            version: p.version.clone(),
            describe: p.describe.clone(),
            data: p.data.clone(),
        })
        .collect();
    let catalogue = Catalogue::of(providers);
    let row = catalogue
        .find(&brush_ref("speckle"))
        .expect("the client lists speckle")
        .clone();
    let resolve = |name: &str| registry.lookup_by_name(name).map(|v| u32::from(v.raw()));
    // Enki's preview, as its client half makes one (`client/sdk/scripts.rs`).
    let preview = |seed: u64| {
        let options = enki::brushes::resolve_options(
            &row.descriptor,
            &OptionValues(Vec::new()),
            resolve,
            |_| None,
        )
        .expect("its options resolve");
        let named = enki::brushes::resolve_named(&row, resolve).expect("its blocks resolve");
        let blocks = StrokeBlocks {
            named,
            tables: Default::default(),
            blueprints: Default::default(),
        };
        let mut run = BrushRun::new(
            &row,
            options,
            blocks,
            seed,
            model.value_count() as u64,
            u64::from(enki_brush_api::wire::MAX_WRITES),
            1 << 20,
        );
        run.targets_mut()
            .add_dab(at, enki_script::stroke::BrushShape::Sphere, 3, |_| true);
        let mut host = ClientHost {
            chunks: chunks.clone(),
            model: Arc::clone(&model),
            hub,
        };
        for _ in 0..1000 {
            hub.begin_period();
            match run.call(&mut host, true) {
                Ok(Called::Ran | Called::Throttled) => {}
                Ok(Called::Idle) => break,
                Err(e) => panic!("the preview fails: {e:?}"),
            }
        }
        assert!(run.caught_up(), "the preview finishes");
        run.changes()
            .into_iter()
            .filter(|(_, before, after)| *before != Some(*after))
            .map(|(pos, _, after)| {
                let name = registry
                    .state_string(manifold_world::BlockId::from_raw(after as u16))
                    .expect("a state the server has")
                    .to_string();
                (pos, name)
            })
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        preview(1234),
        result,
        "the preview at the stroke's seed is the stroke"
    );
    assert_ne!(
        preview(1235),
        result,
        "another seed previews another stroke"
    );
}

#[test]
fn a_fault_refuses_the_stroke_with_its_line() {
    let mut rig = rig();
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at, 2);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    let reply = rig.stroke(1, "broken", at, 2, 7, OptionValues(Vec::new()));
    let ScriptReply::Rejected {
        reason: ScriptReject::BrushFailed { brush, error },
        ..
    } = reply
    else {
        panic!("the stroke is refused by the brush: {reply:?}")
    };
    assert_eq!(brush, format!("{MOD}:broken"));
    assert_eq!(error.code, "patina.fault");
    let text = format!("{:?}", error.text);
    assert!(text.contains("scripts/broken.pta:4: "), "{text}");
    // Nothing was written.
    assert_eq!(rig.cells(min, max), before);
    assert_eq!(rig.commits().len(), commits);
}

#[test]
fn an_over_grant_refuses_the_stroke_and_the_next_still_runs() {
    let mut rig = rig();
    let at = [0, rig.top - 4, 0];
    let work = |n: i64| OptionValues(vec![("work".into(), OptionValue::Int(n))]);
    // Past its call's grant: the fuel hint it leaves out is the point's floor.
    let reply = rig.stroke(1, "toil", at, 4, 1, work(100_000));
    let ScriptReply::Rejected {
        reason: ScriptReject::BrushUnavailable { brush, reason },
        ..
    } = reply
    else {
        panic!("an over-grant refuses the stroke: {reply:?}")
    };
    assert_eq!(brush, format!("{MOD}:toil"));
    assert_eq!(reason, "over-grant");
    // One strike, not a throttle: the brush's next stroke, in its grant, runs.
    let reply = rig.stroke(2, "toil", at, 2, 1, work(1));
    assert!(
        matches!(reply, ScriptReply::Committed { changed: 0, .. }),
        "the next stroke runs: {reply:?}"
    );
    // And so does another brush of the mod.
    let reply = rig.stroke(3, "strata", at, 2, 1, OptionValues(Vec::new()));
    assert!(matches!(reply, ScriptReply::Committed { .. }), "{reply:?}");
}
