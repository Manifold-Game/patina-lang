//! Rung 15, stage 3: the example mods with predicted or client code, published by
//! `patina publish` with the engine's own packer, and what the engine makes of the
//! `.mod`. The packer is E1's library call (`cargo_mod::publish::publish_component`)
//! behind the driver's seam, in-process: the driver builds the mod to ship and hands
//! the component over; the engine checks the declarations, derives the summary,
//! transpiles with its pinned jco, runs the Wasmtime/jco parity gate in Chromium and
//! packs. Needs Node with the pinned jco and Playwright's Chromium, as the engine's
//! own publish does.
//!
//! - `each_example_mod_publishes_with_its_browser_form`: the grapple with its rope
//!   (08-grapple) and the frost staff (12-frost-staff), each: the `.mod` the driver
//!   reports is the packer's; it carries the shipped component and the summary the
//!   engine derived, which says what the build's `contract.toml` says, with the
//!   component's hash; the parity gate's receipt names the component and its cases;
//!   the server derives its browser artifact, and warns of no missing client
//!   artifact for it on either platform.
//! - `a_presser_predicts_and_draws_from_the_published_grapple`: a session with the
//!   published `.mod` installed (not the mod's folder): a press is predicted on the
//!   presser's machine at once and the server agrees, and the rope's `on frame` draws
//!   the rope to the anchor, from the packed component.
//!
//! Since the engine's E2 the gate runs each predicted handler and frame system too,
//! and since its E7 on a stage of its own: the mod's and its dependencies' data (the
//! packer is handed the session's dependency folders), a floor and a wall, the
//! browser half answering from the Wasmtime side's record. Every case of both
//! examples is compared, with no allowance, and each press runs past its first
//! lookup (`every_case_of_the_examples_is_compared_and_runs`).

mod publish_support;
mod support;

use manifold_client_state::overlay::protocol::FrameShape;
use manifold_mod_test::{ModTest, PresserOptions, ServeOptions};
use manifold_modloader::{ContractSummary, ModuleOrigin, ModuleSet, SetModule};
use publish_support::{EXAMPLES, deps_of, publish};
use support::player_pack;

const DT: f32 = 1.0 / 60.0;

/// Rung 15's byte gates (`specs/rung-15.md` section 4), measured + 10%, rounded down, on
/// engine `e4c2c439c3`: each example's published `.mod` (the native artifact), the
/// browser artifact a server derives from it, and the records the parity gate's
/// fixture carries to its browser half for the world cases (as the engine measures
/// them). Measured: the grapple 66,949 / 13,234 / 4,654 bytes, the frost staff
/// 59,645 / 11,235 / 2,017. The gate's case counts are pinned exactly
/// (`publish_support::EXAMPLES`). What publishing takes is printed by
/// `publish_costs.rs`, gated nowhere (jco's and Chromium's time).
const BYTE_GATES: &[(&str, u64, u64, u64)] = &[
    ("patina-grapple", 73_643, 14_557, 5_119),
    ("patina-frost", 65_609, 12_358, 2_218),
];

#[test]
#[ignore = "engine (ladder-on-base L2): the parity stage routes no calls between mods, and the frost staff's predicted press calls base-logic's Cooldown"]
fn each_example_mod_publishes_with_its_browser_form() {
    let tmp = tempfile::tempdir().unwrap();
    let mut modules = Vec::new();
    for example in EXAMPLES {
        let (p, published, dir) = publish(tmp.path(), example);
        let id = example.id;
        let archive_path = dir.join(format!("{id}.mod"));
        assert_eq!(p.archive.as_deref(), Some(archive_path.as_path()));
        assert_eq!(published.path, archive_path);
        assert_eq!(
            p.summary,
            format!(
                "patina: published {id} -> {} ({} KiB)",
                archive_path.to_string_lossy().replace('\\', "/"),
                published.bytes.div_ceil(1024)
            )
        );
        let archive = std::fs::read(&archive_path).unwrap();
        assert_eq!(archive.len() as u64, published.bytes);

        // The shipped component, as the build wrote it.
        let component = p.build.component.clone().expect("built");
        assert_eq!(
            patina_manifold::ship::without_names(&component).unwrap(),
            component,
            "{id}: shipped without its names"
        );
        assert_eq!(
            manifold_mod_archive::read_wasm(&archive).unwrap(),
            component
        );
        let hash = cargo_mod::publish::sha256_hex(&component);

        // The engine's summary says what the build's contract.toml says, with the
        // component's hash and the declarations'.
        let built = ContractSummary::from_toml(
            &std::fs::read_to_string(dir.join("contract.toml")).unwrap(),
        )
        .unwrap();
        let mut unhashed = published.summary.clone();
        assert_eq!(
            unhashed.component_sha256.take().as_deref(),
            Some(hash.as_str())
        );
        assert!(unhashed.declarations_sha256.take().is_some());
        assert_eq!(
            unhashed, built,
            "{id}: the engine's summary and the build's"
        );
        let packed = ContractSummary::from_toml(
            &String::from_utf8(
                manifold_mod_archive::read_member(&archive, "contract.toml").unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(packed, published.summary);

        // The gate's receipt names this component, the pinned tools, the stage its
        // world cases ran on and its cases: since the engine's E2 each predicted
        // handler and frame system is a case, and since its E7 every one is compared,
        // with no allowance.
        let r = &published.receipt;
        assert_eq!(r.source_sha256, hash);
        assert_eq!(r.jco_version, cargo_mod::publish::jco_pin());
        assert_eq!(r.fixture_format, 4);
        assert_eq!(r.stage.as_deref(), Some("1"), "{id}: the gate's stage");
        assert_eq!(
            (
                r.server_cases,
                r.client_cases,
                r.predicted_cases,
                r.matched_cases
            ),
            example.cases,
            "{id}: the gate's cases"
        );
        assert!(
            r.unmodeled.is_empty(),
            "{id}: not compared: {:?}",
            r.unmodeled
        );
        assert!(!r.uncompared_allowed, "{id}: no allowance");
        // What each case ran on the Wasmtime side, for the report.
        let wasm = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(".component.wasm"))
            .unwrap();
        let entry = format!("{}.js", wasm.file_stem().unwrap().to_string_lossy());
        let native = cargo_mod::parity::build_native_gate_with(
            &wasm,
            &dir.join("mod.toml"),
            &entry,
            &deps_of(example),
        )
        .unwrap();
        for c in &native.results {
            eprintln!(
                "gate case: {id}: {} -> {} {:?}",
                c.system_name, c.outcome, c.ops
            );
        }
        // What the gate's fixture carries to its browser half for the world cases, as
        // the engine measures it (`publish_e2e`'s record bytes).
        let records: u64 = native
            .fixture
            .cases
            .iter()
            .filter_map(|c| c.record.as_ref())
            .map(|r| serde_json::to_vec(r).unwrap().len() as u64)
            .sum();

        // What a server sends a browser: the component and the summary it loads by.
        let browser =
            manifold_mod_archive::browser_delivery_artifact(&archive).expect("a browser artifact");
        assert_eq!(
            manifold_mod_archive::read_wasm(&browser).unwrap(),
            component
        );
        let index: serde_json::Value = serde_json::from_slice(
            &manifold_mod_archive::read_bundle(&browser).unwrap()["artifacts.json"],
        )
        .unwrap();
        assert_eq!(
            index["contract"]["component_sha256"].as_str(),
            Some(hash.as_str())
        );
        // The publisher's jco bundle inside the `.mod`, raw: for the report.
        let bundle: usize = manifold_mod_archive::read_bundle(&archive)
            .unwrap()
            .values()
            .map(Vec::len)
            .sum();
        eprintln!(
            "cost: {id}: the .mod {} B, the browser artifact {} B, the gate's records {records} B, \
             the .mod's bundle/ {bundle} B raw",
            archive.len(),
            browser.len(),
        );
        let &(_, mod_gate, browser_gate, records_gate) = BYTE_GATES
            .iter()
            .find(|(gated, ..)| *gated == id)
            .expect("a gate for each example");
        assert!(
            archive.len() as u64 <= mod_gate,
            "{id}: the .mod {} B over its gate {mod_gate}",
            archive.len()
        );
        assert!(
            browser.len() as u64 <= browser_gate,
            "{id}: the browser artifact {} B over its gate {browser_gate}",
            browser.len()
        );
        assert!(
            records <= records_gate,
            "{id}: the gate's records {records} B over its gate {records_gate}"
        );
        modules.push(SetModule::read_archive(&archive_path, ModuleOrigin::Installed).unwrap());
    }

    // The server's own derivation over a module set holding the published mods.
    // The stand-ins' data and the base packs the examples build on, each once.
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    for example in EXAMPLES {
        for d in deps_of(example) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    let standins = manifold_modloader::DevModDirs::new(dirs, None)
        .load()
        .unwrap();
    modules.extend(standins);
    let set = ModuleSet::from_modules(modules).unwrap();
    let (_, artifacts) = manifold_server::mod_delivery::build_delivery_map(&set);
    for example in EXAMPLES {
        let a = &artifacts[example.id];
        assert!(a.native.is_some(), "{}: a native artifact", example.id);
        assert!(a.browser.is_some(), "{}: a browser artifact", example.id);
        assert!(a.summary.is_some());
    }
    let notices = manifold_server::mod_delivery::artifact_notices(
        set.modules().iter().map(|m| (m.id(), m.origin)),
        &artifacts,
    );
    for example in EXAMPLES {
        assert!(
            !notices
                .iter()
                .any(|n| format!("{n:?}").contains(&format!("module {} ", example.id))),
            "{}: {notices:#?}",
            example.id
        );
    }
}

#[test]
#[ignore = "engine (ladder-on-base L2): the parity stage routes no calls between mods, and the grapple's predicted press calls base-logic's Cooldown and base-player's pull"]
fn a_presser_predicts_and_draws_from_the_published_grapple() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, published, _) = publish(tmp.path(), &EXAMPLES[0]);
    let installed = tmp.path().join("mods");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::copy(&published.path, installed.join("patina-grapple.mod")).unwrap();
    let players = tmp.path().join("patina-e2e-published");
    player_pack(
        &players,
        "patina-e2e-published",
        &[
            "patina-grapple:grapple",
            "patina-grapple:grapple--public",
            "patina-grapple:grapple--settings",
            "base:cooldown",
            "base:cooldown--settings",
            "patina-grapple:spotter",
            "patina-grapple:spotter--public",
            "patina-grapple:grapple_rope",
            "patina-grapple:grapple_rope--settings",
        ],
        true,
    );
    support::players_on_base_player(&players);
    // The published grapple installed, and what it builds on beside it: the stand-ins'
    // data and the base packs, with what they need.
    let mut test = ModTest::engine_alone();
    for d in deps_of(&EXAMPLES[0]) {
        test = test.with_dev_mod(d);
    }
    let booted = test
        .with_dev_mod(&players)
        .with_base_packs(&installed)
        .boot()
        .expect("the session boots with the published mod installed");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-published:floor"),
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
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    presser.frame(DT);
    assert!(
        presser.shapes("patina-grapple").is_empty(),
        "no anchor, no rope"
    );

    // Aimed at the floor, as rung 7's test aims: the press shows the anchor on the
    // presser's machine at once, before the server could have answered.
    presser.look(0.0, -0.3);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 10)
        .unwrap();
    presser.hold(&["patina-grapple:grapple"]).unwrap();
    let anchor = support::presser_part(&presser, "patina-grapple:grapple--public")
        .filter(|b| b.first() == Some(&1));
    assert!(anchor.is_some(), "predicted at once");
    for _ in 0..4 {
        server
            .step_with_pressers(&mut [], &mut [&mut presser], 1)
            .unwrap();
        presser.hold(&["patina-grapple:grapple"]).unwrap();
    }
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 1)
        .unwrap();
    assert!(presser.take_undone().is_empty(), "the server agreed");
    assert!(
        presser.divergences().is_empty(),
        "{:#?}",
        presser.divergences()
    );

    presser.frame(DT);
    let ropes = presser
        .shapes("patina-grapple")
        .into_iter()
        .filter(|s| matches!(s.shape, FrameShape::Rope { .. }))
        .count();
    assert_eq!(ropes, 1, "the rope, drawn by the packed component");
}

/// Every case of both examples compared, and each predicted press run past its first
/// world lookup, recording what it does (its cue, cooldown, motion): since the
/// engine's E7 the gate's stage holds the mod's and its dependencies' data, a floor
/// and a wall a trace meets, and its browser half answers every import from the
/// Wasmtime side's record. (Before it, the grapple's and the spotter's presses
/// returned at their aim trace, uncompared, and the frost staff's cast was refused
/// at its first asset key.)
#[test]
#[ignore = "engine (ladder-on-base L2): the parity stage routes no calls between mods, and the frost staff's predicted press calls base-logic's Cooldown"]
fn every_case_of_the_examples_is_compared_and_runs() {
    let tmp = tempfile::tempdir().unwrap();
    for example in EXAMPLES {
        let (_, published, dir) = publish(tmp.path(), example);
        let r = &published.receipt;
        assert!(r.unmodeled.is_empty(), "{}: {:?}", example.id, r.unmodeled);
        assert!(!r.uncompared_allowed, "{}: no allowance", example.id);
        assert_eq!(
            r.matched_cases,
            r.server_cases + r.client_cases + r.predicted_cases + 2,
            "{}: every case matched",
            example.id
        );
        let wasm = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().ends_with(".component.wasm"))
            .unwrap();
        let entry = format!("{}.js", wasm.file_stem().unwrap().to_string_lossy());
        let native = cargo_mod::parity::build_native_gate_with(
            &wasm,
            &dir.join("mod.toml"),
            &entry,
            &deps_of(example),
        )
        .unwrap();
        for c in native
            .results
            .iter()
            .filter(|c| c.system_name.contains(".on press("))
        {
            assert!(
                c.outcome != "refused" && !c.ops.is_empty(),
                "{}: {} ran to {} {:?}",
                example.id,
                c.system_name,
                c.outcome,
                c.ops
            );
        }
    }
}
