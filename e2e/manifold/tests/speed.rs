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
use patina_bench_kernels::KERNELS;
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

/// A Patina component's parts, at their declared values: those the build's shape
/// ledger (`.patina/shapes.txt` in the mod folder) lists for it. A component has a
/// `--public` part only with a `sync var`, a `--settings` part only with a setting.
fn patina_parts(mod_dir: &Path, component: &str) -> Vec<String> {
    let ledger = std::fs::read_to_string(mod_dir.join(".patina/shapes.txt"))
        .expect("the build wrote its shape ledger");
    let parts: Vec<String> = ledger
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|part| {
            *part == component || part.strip_prefix(component).is_some_and(|r| r.starts_with("--"))
        })
        .map(|part| format!("\"{PATINA}:{part}\": ()"))
        .collect();
    assert!(!parts.is_empty(), "the Patina bench mod has a `{component}`");
    parts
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
    let rust = rust_guest();
    let pack = tmp.path().join(PACK);
    support::player_pack(&pack, PACK, &[], true);
    for k in KERNEL_COMPONENTS.iter().chain(&["idle", "scout"]) {
        archetype(&pack, &format!("p-{k}"), &patina_parts(&dir, k));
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
    let mut marker = patina_parts(&dir, "marker");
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
        json_list(ticks.iter().map(|t| format!("{:.1}", t.wall_us as f64 / per))),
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
            format!("{PACK}:p-{kernel}"),
        ),
        _ => (RUST, format!("{RUST}:{kernel}"), format!("{PACK}:r-{kernel}")),
    };
    let at = rig.at + glam::Vec3::new(-6.0, 0.0, 4.0);
    let entity = support::spawn(&mut rig.server, &archetype, at);
    until_runs(&mut rig.server, module, WARM);
    let ticks = measured(&mut rig.server, module);
    let result = first_int(&mut rig.server, entity, &key);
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

/// A grid of `name` things, `cols` x `rows`, `apart` metres apart, from `corner`.
fn grid(rig: &mut Rig, name: &str, (cols, rows): (usize, usize), apart: f32, corner: glam::Vec3) -> Vec<u64> {
    (0..cols * rows)
        .map(|i| {
            let at = corner
                + glam::Vec3::new((i % cols) as f32 * apart, 0.0, (i / cols) as f32 * apart);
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
    let scouts = grid(rig, name, SCOUTS, 2.0, corner + glam::Vec3::new(0.5, 0.0, 0.5));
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
    if wanted("scouts") {
        let corner = rig.at + glam::Vec3::new(10.0, 0.0, 14.0)
            - glam::Vec3::new(14.0, 0.0, 14.0);
        let markers = grid(&mut rig, "marker", MARKERS, 2.0, corner);
        rig.server.step(2).unwrap();
        let patina = scouts(&mut rig, "patina");
        let rust = scouts(&mut rig, "rust-wasm");
        assert_eq!(patina, rust, "the scouts of both languages saw as many markers");
        despawn(&mut rig.server, &markers);
    }
    let problems = support::problems(&mut rig.server);
    assert!(problems.is_empty(), "no script problems: {problems:#?}");
}
