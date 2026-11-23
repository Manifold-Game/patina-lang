//! The speed benchmark in the engine (`docs/performance.md`): the Patina mod
//! (`bench/patina`) and the Rust wasm guest (`bench/rust-guest`, the same kernels as
//! the native row, `bench/kernels`) in one headless server, on the same sandbox: the
//! game-module engine's Cranelift, fuel metering and NaN canonicalisation.
//!
//! Each kernel is a component whose entity timer runs it every tick. For each
//! language and kernel, one entity of that kernel's archetype is spawned alone; its
//! timer runs [`WARM`] times, then [`RUNS`] measured runs, one a tick, each read from
//! the engine's cost ledger: the wall time and fuel of the mod's timer system for
//! that tick (the delta of its row, which only that entity's timer used). The tick's
//! own wall time is printed beside. Every answer is checked against the native
//! kernel's, computed here.
//!
//! The scouts (the gameplay workload): [`MARKERS`] markers on a grid and [`SCOUTS`]
//! scouts among them, all of one language at a time, every scout's timer due every
//! tick; per tick and per scout run. The idle timer (a body that only counts) is the
//! dispatch's own cost.
//!
//! One JSON line a row on stdout, for `bench/run.sh`. The figures mean something
//! only at release, pinned (`taskset -c 0-3`), with the machine to itself: the test
//! is ignored, and `bench/run.sh` runs it. It needs the Rust guest built first
//! (`bench/run.sh` does it with the engine's own `cargo-mod`).

mod support;

use std::path::{Path, PathBuf};
use std::time::Instant;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use patina::driver::EditorCheck;
use patina_bench_kernels::KERNELS;
use patina_manifold::decls;
use patina_sema::ComponentSig;
use support::{Session, repo};

const PATINA: &str = "patina-bench";
const RUST: &str = "rust-bench";
const PACK: &str = "patina-e2e-bench";

const WARM: usize = 3;
const RUNS: usize = 9;

/// The gameplay workload's size: scouts in a block of 6 x 8, 2 m apart, among
/// markers in a block of 20 x 20, 2 m apart. Scouts are fewer than the engine's 64
/// searches a mod may make in a tick, and what they find and read stays under its
/// 16,384 rows (`docs/limits.md`, Finding).
const SCOUTS: (usize, usize) = (6, 8);
const MARKERS: (usize, usize) = (20, 20);

/// The components each language has a kernel in, by kernel name (the native names).
const KERNEL_COMPONENTS: [&str; 5] = ["ints", "floats", "structs", "maps", "strings"];

struct Rig {
    server: Server,
    _ada: Client,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// The Rust guest's folder, built by `cargo-mod` (its contract summary beside
/// `mod.toml` says so).
fn rust_guest() -> PathBuf {
    let dir = std::env::var_os("PATINA_BENCH_RUST_GUEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("bench/rust-guest"));
    assert!(
        dir.join("contract.toml").exists(),
        "the Rust guest in {} is not built: run bench/run.sh, or `cargo-mod build` there",
        dir.display()
    );
    dir
}

/// Copy the Patina bench mod's sources (`mod.toml` and `scripts/`) to `to`.
fn copy_patina(to: &Path) {
    let from = repo().join("bench/patina");
    std::fs::create_dir_all(to.join("scripts")).unwrap();
    std::fs::copy(from.join("mod.toml"), to.join("mod.toml")).unwrap();
    for f in std::fs::read_dir(from.join("scripts")).unwrap() {
        let f = f.unwrap().path();
        std::fs::copy(&f, to.join("scripts").join(f.file_name().unwrap())).unwrap();
    }
}

fn archetype(pack: &Path, name: &str, parts: &[String]) {
    let parts: String = parts.iter().map(|p| format!("        {p},\n")).collect();
    support::write(
        pack,
        &format!("data/archetypes/{name}.ron"),
        &format!(
            "Archetype(id: \"{PACK}:{name}\", persistence: Session,\n    components: {{\n        \"manifold-sim:position\": (),\n{parts}    }},\n)\n"
        ),
    );
}

/// A Patina component's parts, at their declared values: those the compiler gives
/// it (`patina_manifold::decls::parts`), from the mod's own components as the
/// front-end check knows them. A component has a `--public` part only with a
/// `sync var`, a `--settings` part only with a setting.
fn patina_parts(components: &[ComponentSig], component: &str) -> Vec<String> {
    let c = components
        .iter()
        .find(|c| c.foreign.is_none() && c.is_component() && decls::snake(&c.name) == component)
        .unwrap_or_else(|| panic!("the Patina bench mod has a `{component}`"));
    decls::parts(c)
        .iter()
        .map(|part| format!("\"{}\": ()", part.key(PATINA)))
        .collect()
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(PATINA);
    copy_patina(&dir);
    let mut session = Session::open(&dir, &[]);
    let built = session.build().expect("the Patina bench mod compiles");
    eprintln!(
        "the Patina bench mod: {} bytes, built in {:?}",
        built.size, built.took
    );
    // The parts the compiler gives each component. The shape ledger
    // (`.patina/shapes.txt`) is a release's to write (D09), not a build's.
    let components = session
        .driver
        .check_for_editor(EditorCheck::Front)
        .expect("the Patina bench mod checks")
        .analysis
        .expect("a front-end check keeps its analysis")
        .components
        .clone();
    let rust = rust_guest();
    let pack = tmp.path().join(PACK);
    support::player_pack(&pack, PACK, &[], true);
    for k in KERNEL_COMPONENTS.iter().chain(&["idle", "scout"]) {
        archetype(&pack, &format!("p-{k}"), &patina_parts(&components, k));
        let fields = match *k {
            "idle" => "runs: 0",
            "scout" => "seen: 0, closest: 0.0",
            _ => "result: 0",
        };
        archetype(
            &pack,
            &format!("r-{k}"),
            &[format!("\"{RUST}:{k}\": ({fields})")],
        );
    }
    // The diagnostics (bench/patina/scripts/diag.pta), and `maps` with 16 buckets.
    for d in ["ints_by_adding", "maps_no_map", "structs_flat"] {
        archetype(&pack, &format!("p-{d}"), &patina_parts(&components, d));
    }
    let mut maps16 = patina_parts(&components, "maps");
    for p in &mut maps16 {
        if p.contains("--settings") {
            *p = format!("\"{PATINA}:maps--settings\": (n: 100000, buckets: 16)");
        }
    }
    archetype(&pack, "p-maps16", &maps16);
    let mut marker = patina_parts(&components, "marker");
    marker.push(format!("\"{RUST}:marker\": (kind: 0)"));
    archetype(&pack, "marker", &marker);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&rust)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|player| support::body_of(&mut server, player));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step(40).unwrap();
    let at = support::position(&mut server, body.expect("ada's body"));
    Rig {
        server,
        _ada: ada,
        at,
        _tmp: tmp,
    }
}

/// A mod's timer system's row in the engine's cost ledger: calls, fuel, wall µs.
fn timers_row(server: &mut Server, module: &'static str) -> (u64, u64, u64) {
    server
        .with_world(move |world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            costs
                .entries(Some(module))
                .iter()
                .filter(|r| r.name.contains("timers"))
                .fold((0, 0, 0), |(c, f, w), r| {
                    (c + r.stats.calls, f + r.stats.fuel, w + r.stats.wall_us)
                })
        })
        .unwrap()
}

/// Every row of a mod's ledger, to show which one is the timer system.
fn rows(server: &mut Server, module: &'static str) -> Vec<String> {
    server
        .with_world(move |world| {
            let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
            costs
                .entries(Some(module))
                .iter()
                .map(|r| format!("{} ({} calls)", r.name, r.stats.calls))
                .collect::<Vec<_>>()
        })
        .unwrap()
}

fn despawn(server: &mut Server, entities: &[u64]) {
    let entities = entities.to_vec();
    server
        .with_world(move |world| {
            for e in entities {
                let entity = manifold_ecs::Entity::from_bits(e).expect("an entity");
                let _ = world.despawn_with(
                    entity,
                    manifold_ecs::DespawnReason::Destroyed,
                    manifold_ecs::Cause::TickEnd,
                );
            }
        })
        .unwrap();
}

/// One measured tick: the timer system's wall µs and fuel, and the tick's wall µs.
#[derive(Default)]
struct Tick {
    calls: u64,
    wall_us: u64,
    fuel: u64,
    tick_us: f64,
}

fn tick(server: &mut Server, module: &'static str) -> Tick {
    let before = timers_row(server, module);
    let started = Instant::now();
    server.step(1).unwrap();
    let tick_us = started.elapsed().as_secs_f64() * 1e6;
    let after = timers_row(server, module);
    Tick {
        calls: after.0 - before.0,
        fuel: after.1 - before.1,
        wall_us: after.2 - before.2,
        tick_us,
    }
}

/// Ticks until `module`'s timer system has run `n` times.
fn until_runs(server: &mut Server, module: &'static str, n: usize) {
    let mut ran = 0;
    for _ in 0..200 {
        if tick(server, module).calls > 0 {
            ran += 1;
            if ran == n {
                return;
            }
        }
    }
    panic!(
        "{module}'s timers did not run {n} times in 200 ticks: {:#?}",
        rows(server, module)
    );
}

/// `RUNS` measured ticks, each of which must run the timer system once.
fn measured(server: &mut Server, module: &'static str) -> Vec<Tick> {
    (0..RUNS)
        .map(|_| {
            let t = tick(server, module);
            assert_eq!(t.calls, 1, "{module}'s timer system ran once in the tick");
            t
        })
        .collect()
}

fn json_list<T: std::fmt::Display>(of: impl Iterator<Item = T>) -> String {
    of.map(|v| v.to_string()).collect::<Vec<_>>().join(", ")
}

fn print_row(lang: &str, kernel: &str, result: i64, ticks: &[Tick], per: usize) {
    let per = per as f64;
    println!(
        "{{\"lang\": \"{lang}\", \"kernel\": \"{kernel}\", \"result\": {result}, \"runs_us\": [{}], \"fuel\": [{}], \"tick_us\": [{}], \"per\": {per}}}",
        json_list(
            ticks
                .iter()
                .map(|t| format!("{:.1}", t.wall_us as f64 / per))
        ),
        json_list(ticks.iter().map(|t| format!("{:.0}", t.fuel as f64 / per))),
        json_list(ticks.iter().map(|t| format!("{:.1}", t.tick_us))),
    );
}

/// The first int of a Patina part, or the first field of a Rust guest's component.
fn first_int(server: &mut Server, entity: u64, key: &str) -> i64 {
    let bytes = support::part(server, entity, key);
    let mut at = 0;
    support::int_at(&bytes, &mut at)
}

fn kernel(rig: &mut Rig, lang: &str, kernel: &str, expected: Option<i64>) {
    let (module, key, archetype) = match lang {
        "patina" => (
            PATINA,
            format!("{PATINA}:{kernel}--public"),
            format!("p-{kernel}"),
        ),
        _ => (RUST, format!("{RUST}:{kernel}"), format!("r-{kernel}")),
    };
    run_one(rig, module, &archetype, &key, (lang, kernel), expected);
}

/// Spawn one entity of `archetype` alone, measure its timer's runs, check its answer
/// (the first int of `key`) and print the row as `label`.
fn run_one(
    rig: &mut Rig,
    module: &'static str,
    archetype: &str,
    key: &str,
    (lang, kernel): (&str, &str),
    expected: Option<i64>,
) {
    let at = rig.at + glam::Vec3::new(-6.0, 0.0, 4.0);
    let entity = support::spawn(&mut rig.server, &format!("{PACK}:{archetype}"), at);
    until_runs(&mut rig.server, module, WARM);
    let ticks = measured(&mut rig.server, module);
    let result = first_int(&mut rig.server, entity, key);
    despawn(&mut rig.server, &[entity]);
    rig.server.step(2).unwrap();
    if let Some(expected) = expected {
        assert_eq!(
            result, expected,
            "{lang}'s {kernel} gave {result}, native gave {expected}"
        );
    }
    print_row(lang, kernel, result, &ticks, 1);
}

/// What `MapsNoMap` gives: the maps kernel's draws and keys, summed.
fn draws_alone(count: i64, buckets: i64) -> i64 {
    let (mut seed, mut check) = (12345i64, 0);
    for _ in 1..=count {
        seed = seed * 16807 % 2147483647;
        check += seed % buckets;
    }
    check
}

/// A grid of `name` things, `cols` x `rows`, `apart` metres apart, from `corner`.
fn grid(
    rig: &mut Rig,
    name: &str,
    (cols, rows): (usize, usize),
    apart: f32,
    corner: glam::Vec3,
) -> Vec<u64> {
    (0..cols * rows)
        .map(|i| {
            let at =
                corner + glam::Vec3::new((i % cols) as f32 * apart, 0.0, (i / cols) as f32 * apart);
            support::spawn(&mut rig.server, &format!("{PACK}:{name}"), at)
        })
        .collect()
}

/// The scouts of `lang` among the markers: what each found (the sum of `seen`).
fn scouts(rig: &mut Rig, lang: &str) -> i64 {
    let (module, key, name) = match lang {
        "patina" => (PATINA, format!("{PATINA}:scout--public"), "p-scout"),
        _ => (RUST, format!("{RUST}:scout"), "r-scout"),
    };
    // The markers' block starts 4 m ahead; the scouts' sits inside it.
    let corner = rig.at + glam::Vec3::new(10.0, 0.0, 14.0);
    let scouts = grid(
        rig,
        name,
        SCOUTS,
        2.0,
        corner + glam::Vec3::new(0.5, 0.0, 0.5),
    );
    until_runs(&mut rig.server, module, WARM);
    let ticks = measured(&mut rig.server, module);
    let seen: i64 = scouts
        .iter()
        .map(|s| first_int(&mut rig.server, *s, &key))
        .sum();
    despawn(&mut rig.server, &scouts);
    rig.server.step(2).unwrap();
    print_row(lang, "scouts", seen, &ticks, scouts.len());
    eprintln!(
        "[{lang}] scouts: {seen} markers seen in all by {} scouts in a tick",
        scouts.len()
    );
    seen
}

#[test]
#[ignore = "speed bench: run by bench/run.sh (release, pinned, the machine to itself)"]
fn speed() {
    if cfg!(debug_assertions) {
        eprintln!("the speed bench measures only at release: run it with --release");
        return;
    }
    let mut rig = rig();
    let only: Vec<String> = std::env::var("BENCH_ONLY")
        .map(|v| v.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let wanted = |k: &str| only.is_empty() || only.iter().any(|o| o == k);
    for (name, native) in KERNELS {
        if !wanted(name) {
            continue;
        }
        let expected = native();
        for lang in ["patina", "rust-wasm"] {
            kernel(&mut rig, lang, name, Some(expected));
        }
    }
    if wanted("idle") {
        for lang in ["patina", "rust-wasm"] {
            kernel(&mut rig, lang, "idle", None);
        }
    }
    if wanted("diag") {
        use patina_bench_kernels as k;
        let diag: [(&str, &str, &str, i64); 4] = [
            (
                "ints-by-adding",
                "p-ints_by_adding",
                "ints_by_adding",
                k::ints(100_000),
            ),
            (
                "maps-no-map",
                "p-maps_no_map",
                "maps_no_map",
                draws_alone(100_000, 256),
            ),
            ("maps-16-buckets", "p-maps16", "maps", k::maps(100_000, 16)),
            (
                "structs-flat",
                "p-structs_flat",
                "structs_flat",
                k::structs(300_000),
            ),
        ];
        for (name, archetype, component, expected) in diag {
            let key = format!("{PATINA}:{component}--public");
            run_one(
                &mut rig,
                PATINA,
                archetype,
                &key,
                ("patina-diag", name),
                Some(expected),
            );
        }
    }
    if wanted("scouts") {
        let corner = rig.at + glam::Vec3::new(10.0, 0.0, 14.0) - glam::Vec3::new(14.0, 0.0, 14.0);
        let markers = grid(&mut rig, "marker", MARKERS, 2.0, corner);
        rig.server.step(2).unwrap();
        let patina = scouts(&mut rig, "patina");
        let rust = scouts(&mut rig, "rust-wasm");
        assert_eq!(
            patina, rust,
            "the scouts of both languages saw as many markers"
        );
        despawn(&mut rig.server, &markers);
    }
    let problems = support::problems(&mut rig.server);
    assert!(problems.is_empty(), "no script problems: {problems:#?}");
}

/// The bare wasm module of `bench/kernels-wasm`, built by `bench/run.sh`.
fn kernels_wasm() -> PathBuf {
    let path = std::env::var_os("PATINA_BENCH_KERNELS_WASM")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            repo()
                .join("bench/target/wasm32-unknown-unknown/release/patina_bench_kernels_wasm.wasm")
        });
    assert!(
        path.exists(),
        "{} is not built: run bench/run.sh",
        path.display()
    );
    path
}

/// The sandbox's own cost, taken apart: `bench/kernels` (the Rust guest's code) as a
/// bare wasm module on the engine's game-module wasmtime (its Cranelift and its
/// configuration), with no component, host or dispatch: as it is (`wasm`), with the
/// engine's fuel meter (`wasm+meter`), and with the meter and the NaN rewrite, in the
/// order the engine applies them (`wasm+meter+nan`, what a delivered mod runs).
/// Each call is timed alone; [`WARM`] calls first, then [`RUNS`].
#[test]
#[ignore = "speed bench: run by bench/run.sh (release, pinned, the machine to itself)"]
fn sandbox() {
    if cfg!(debug_assertions) {
        eprintln!("the speed bench measures only at release: run it with --release");
        return;
    }
    let plain = std::fs::read(kernels_wasm()).unwrap();
    let metered = manifold_wasm_meter::instrument_core_module(&plain).expect("it meters");
    let canonical = manifold_wasm_meter::canonicalize_nans(&metered).expect("it rewrites");
    let host = manifold_wasm_host::WasmHostEngine::new_game_module_sandboxed().unwrap();
    let engine = host.inner();
    let sizes: [(i64, i64); 6] = {
        use patina_bench_kernels::sizes as z;
        [
            (z::INTS_N, 0),
            (z::FLOATS_SIDE, z::FLOATS_ITERS),
            (z::STRUCTS_STEPS, 0),
            (z::MAPS_DRAWS, z::MAPS_BUCKETS),
            (z::STRINGS_KEYS, 0),
            (z::INTS_N, 0),
        ]
    };
    let kernels = KERNELS.iter().chain(&patina_bench_kernels::DIAGNOSTICS);
    for ((name, native), (a, b)) in kernels.zip(sizes) {
        // A wasm export's name has `_` where the kernel's has `-`.
        let export = name.replace('-', "_");
        let expected = native();
        for (variant, code) in [
            ("wasm", &plain),
            ("wasm+meter", &metered),
            ("wasm+meter+nan", &canonical),
        ] {
            let module = wasmtime::Module::new(engine, code).expect("it compiles");
            let mut store = wasmtime::Store::new(engine, ());
            store.set_epoch_deadline(1_000_000);
            let instance =
                wasmtime::Instance::new(&mut store, &module, &[]).expect("it instantiates");
            // A metered module's fuel left: set high before each call, read after.
            let fuel = instance.get_global(&mut store, manifold_wasm_meter::FUEL_EXPORT);
            const FULL: i64 = i64::MAX / 2;
            let f = instance
                .get_typed_func::<(i64, i64), i64>(&mut store, &export)
                .expect("the kernel is exported");
            for _ in 0..WARM {
                if let Some(g) = &fuel {
                    g.set(&mut store, wasmtime::Val::I64(FULL)).unwrap();
                }
                f.call(&mut store, (a, b)).unwrap();
            }
            let mut spent = Vec::new();
            let runs: Vec<String> = (0..RUNS)
                .map(|_| {
                    if let Some(g) = &fuel {
                        g.set(&mut store, wasmtime::Val::I64(FULL)).unwrap();
                    }
                    let started = Instant::now();
                    let got = f.call(&mut store, (a, b)).unwrap();
                    let us = started.elapsed().as_secs_f64() * 1e6;
                    assert_eq!(got, expected, "{variant}'s {name}");
                    if let Some(g) = &fuel {
                        spent.push(FULL - g.get(&mut store).unwrap_i64());
                    }
                    format!("{us:.1}")
                })
                .collect();
            let fuel_field = if spent.is_empty() {
                String::new()
            } else {
                format!(", \"fuel\": [{}]", json_list(spent.iter()))
            };
            println!(
                "{{\"lang\": \"{variant}\", \"kernel\": \"{name}\", \"result\": {expected}, \"runs_us\": [{}]{fuel_field}}}",
                runs.join(", ")
            );
        }
    }
}
