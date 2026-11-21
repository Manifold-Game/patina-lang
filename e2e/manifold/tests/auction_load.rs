//! Rung 10 under load, in a headless Manifold server: what a map costs as it grows,
//! and where the first limit is. Printed for the report (`docs/slice-10-report.md`);
//! the times mean something only at release, the test binary pinned and the machine
//! otherwise idle.
//!
//! The maps are `auction_load_bench.pta`, written into a copy of the auction's mod:
//! a map of ints (`Scores`) and one of a struct with nothing one of a kind in it
//! (`Rows`), each a component of its own on one entity, filled and read by requests
//! from one player standing by it.
//!
//! - `a_map_at_a_thousand_entries`: the fuel and the time of a run that reads one
//!   key and of one that loops over every entry, at a thousand entries, and the
//!   part's bytes.
//! - `an_int_map_as_it_grows`: the same for a map of ints at 1,000 to 65,536
//!   entries, and a run adding a thousand to it.
//! - `where_a_map_meets_its_first_limit`: a map grown until a run is first refused,
//!   and what the creator is told then.
//!
//! Run it one test at a time (`--test-threads 1`).

mod support;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, body_of, copy_sources, player_pack, repo, spawn, write};

const MOD: &str = "patina-auction";
const BENCH: &str = include_str!("auction_load_bench.pta");

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

fn zigzag(n: i64, out: &mut Vec<u8>) {
    let mut v = ((n << 1) ^ (n >> 63)) as u64;
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn ints(values: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in values {
        zigzag(*v, &mut out);
    }
    out
}

/// A row of the engine's cost ledger for one of the mod's labels.
#[derive(Clone, Copy, Debug, Default)]
struct Cost {
    calls: u64,
    fuel: u64,
}

struct Run {
    server: Server,
    ada: Client,
    body: u64,
    ledger: u64,
    peer: u64,
    player: [u8; 16],
    /// Requests sent since the rate's window began.
    sent: u32,
    _tmp: tempfile::TempDir,
}

impl Run {
    fn boot() -> Run {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(MOD);
        copy_sources(MOD, &dir);
        write(&dir, "scripts/auction_load_bench.pta", BENCH);
        write(
            &dir,
            "data/archetypes/ledger.ron",
            r#"Archetype(id: "patina-auction:ledger", persistence: Saved,
    components: {
        "manifold-sim:position": (),
        "patina-auction:scores": (),
        "patina-auction:rows": (),
        "patina-auction:wides": (),
    })
"#,
        );
        let content = repo().join("tests/mods/test-patina");
        // The purse and the mail are base-items' (ladder-on-base).
        let base = support::base_packs(&["base-items"]);
        let with: Vec<std::path::PathBuf> =
            std::iter::once(content.clone()).chain(base.iter().cloned()).collect();
        let mut session = Session::open(&dir, &with);
        session
            .save("auction_load_bench.pta", BENCH)
            .expect("the bench compiles");
        let players = tmp.path().join("patina-e2e-player");
        player_pack(
            &players,
            "patina-e2e-player",
            &[
                "base:coin_purse",
                "base:coin_purse--owner",
            ],
            true,
        );
        let mut test = ModTest::at(&dir).with_dev_mod(&content);
        for d in &base {
            test = test.with_dev_mod(d);
        }
        let booted = test
            .with_dev_mod(&players)
            .boot()
            .expect("the mod boots");
        let mut server = booted
            .serve_with(
                ServeOptions::default()
                    .development()
                    .fill_block("patina-e2e-player:floor"),
            )
            .expect("a development session");
        let mut ada = server.join("ada").expect("ada joins");
        server
            .step_until(&mut [&mut ada], 2000, |c| c[0].chunk_frames() > 0)
            .expect("ada is streamed the world");
        server.step_with(&mut [&mut ada], 5).unwrap();
        let (peer, player) = server
            .with_world(|world| {
                world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .next()
                    .map(|e| (e.player_id, e.persistent_uuid.0))
            })
            .unwrap()
            .expect("ada is connected");
        let body = body_of(&mut server, peer).expect("ada has a body");
        let at = support::position(&mut server, body);
        let ledger = spawn(
            &mut server,
            "patina-auction:ledger",
            at + glam::Vec3::new(2.0, 0.0, 0.0),
        );
        server.step_with(&mut [&mut ada], 3).unwrap();
        Run {
            server,
            ada,
            body,
            ledger,
            peer,
            player,
            sent: 0,
            _tmp: tmp,
        }
    }

    /// A request to `component`'s handler `name`, as the engine takes one from
    /// ada's client. A player sends each request at most five times a second:
    /// past that, a second goes by first.
    fn submit(&mut self, component: &'static str, name: &'static str, values: Vec<u8>) {
        if self.sent == 5 {
            self.server.step_with(&mut [&mut self.ada], 41).unwrap();
            self.sent = 0;
        }
        self.sent += 1;
        let (peer, player, ledger) = (self.peer, self.player, self.ledger);
        self.server
            .with_world(move |world| {
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    Entity::from_bits(ledger).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world,
                    peer,
                    player,
                    subject,
                    &format!("patina-auction:{component}"),
                    name,
                    values,
                    false,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap()
            .expect("the request is taken");
    }

    /// [`Run::submit`], then ticks for it to run (a mod over its budget may have
    /// a run wait up to four).
    fn request(&mut self, component: &'static str, name: &'static str, values: Vec<u8>) {
        self.submit(component, name, values);
        self.server.step_with(&mut [&mut self.ada], 6).unwrap();
    }

    /// The ledger's row for a handler, by its name in the module's labels. The
    /// ledger keeps a rolling window of ticks.
    fn cost(&mut self, label: &str) -> Cost {
        let label = label.to_string();
        self.server
            .with_world(move |world| {
                let costs = world.resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>();
                costs
                    .labels(Some(MOD))
                    .iter()
                    .find(|r| r.name.contains(label.as_str()))
                    .map(|r| Cost {
                        calls: r.stats.calls,
                        fuel: r.stats.fuel,
                    })
                    .unwrap_or_default()
            })
            .unwrap()
    }

    /// The ledger's window, ticks.
    fn window(&mut self) -> u32 {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                    .window()
            })
            .unwrap()
    }

    /// One run of `component`'s `name` with `values`, alone in the ledger's window:
    /// its fuel, and the wall time of the tick it ran in.
    fn measure(
        &mut self,
        component: &'static str,
        name: &'static str,
        values: Vec<u8>,
    ) -> (u64, u128) {
        let label = format!("{}.request {name}", title(component));
        let quiet = self.window() + 1;
        self.server.step_with(&mut [&mut self.ada], quiet).unwrap();
        self.sent = 0;
        assert_eq!(
            self.cost(&label).calls,
            0,
            "`{label}` has the window to itself"
        );
        self.submit(component, name, values);
        for _ in 0..3 {
            let t = std::time::Instant::now();
            self.server.step_with(&mut [&mut self.ada], 1).unwrap();
            let us = t.elapsed().as_micros();
            let c = self.cost(&label);
            if c.calls > 0 {
                assert_eq!(c.calls, 1, "`{label}` ran once");
                return (c.fuel, us);
            }
        }
        panic!("`{label}` did not run");
    }

    /// How many entries the map in `component`'s part holds: its first field's
    /// length.
    fn entries(&mut self, component: &str) -> (u64, usize) {
        let bytes = support::part(
            &mut self.server,
            self.ledger,
            &format!("patina-auction:{component}"),
        );
        (support::varint(&bytes, &mut 0), bytes.len())
    }

    /// Fill `component`'s map up to `upto` entries, `chunk` a run. False at the
    /// first run that leaves a problem.
    fn fill(&mut self, component: &'static str, from: i64, upto: i64, chunk: i64) -> bool {
        let mut at = from;
        while at <= upto {
            let end = (at + chunk - 1).min(upto);
            self.request(component, "fill", ints(&[at, end]));
            if !self.problems().is_empty() {
                return false;
            }
            at = end + 1;
        }
        true
    }

    fn problems(&mut self) -> Vec<String> {
        support::problems(&mut self.server)
            .iter()
            .map(|p| p.notice())
            .collect()
    }
}

/// What was measured on engine `0725a3d95` (2026-11-15), each run alone in the cost
/// ledger's window: a map, its entries, a run, its fuel. Fuel is the same in either
/// profile; each is held to these with a tenth of slack (as rungs 8 and 9 hold
/// theirs).
///
/// (Before a part a run did not write was left alone and a map's part was read with
/// the straight-line reader: at a thousand, ints 336,846 and 368,896, struct rows
/// 863,161 and 907,191; grown, a key read 448,025, 1,822,020, 8,661,168 and
/// 39,868,934.)
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
///
/// The grown map's last step (2026-11-19, engine `0597df60a2`, release, pinned): a
/// map holds at most 65,536 entries and since engine D67a a run adding past that
/// is refused at its write, so the last thousand is added at 64,536, filling it;
/// its two pins are that run's measure. The pin of a thousand added at 65,536
/// (16,548,865) is retired: that run is refused now (spending the same fuel).
const PINNED: &[(&str, i64, &str, u64)] = &[
    ("scores", 1_000, "one key", 141_256),
    ("scores", 1_000, "every entry", 178_750),
    ("rows", 1_000, "one key", 324_727),
    ("rows", 1_000, "every entry", 362_223),
    // The grown map's one-key runs from perf/cost-items (2026-11-21, engine
    // `cf51a64ea5`, release, pinned): the write-back compares the part's bytes
    // eight at a time (criterion 4's C04). 254,888, 1,034,883, 4,904,547, 22,183,476
    // and 22,539,434 before.
    ("scores, grown", 1_000, "one key", 144_954),
    ("scores, grown", 1_000, "a thousand more", 634_208),
    ("scores, grown", 4_000, "one key", 584_447),
    ("scores, grown", 4_000, "a thousand more", 1_253_735),
    ("scores, grown", 16_000, "one key", 2_648_987),
    ("scores, grown", 16_000, "a thousand more", 4_405_331),
    ("scores, grown", 64_536, "one key", 11_664_531),
    ("scores, grown", 64_536, "a thousand more", 16_936_772),
    ("scores, grown", 65_536, "one key", 11_850_281),
];

/// Hold a run's fuel to what was pinned for it.
fn held_to_its_pin(map: &str, at: i64, run: &str, fuel: u64) {
    if let Some((.., pinned)) = PINNED
        .iter()
        .find(|(m, n, r, _)| *m == map && *n == at && *r == run)
    {
        assert!(
            fuel * 10 <= pinned * 11,
            "{map} at {at}, {run}: {fuel} fuel is over the {pinned} pinned by more than a tenth"
        );
    }
}

fn title(component: &str) -> &'static str {
    match component {
        "scores" => "Scores",
        "wides" => "Wides",
        _ => "Rows",
    }
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn a_map_at_a_thousand_entries() {
    let mut r = Run::boot();
    eprintln!("== rung 10: a map at a thousand entries ({}) ==", profile());
    for component in ["scores", "rows"] {
        assert!(r.fill(component, 1, 1000, 200), "{:#?}", r.problems());
        let (n, bytes) = r.entries(component);
        assert_eq!(n, 1000, "{component} holds a thousand");
        let (one, one_us) = r.measure(component, "one", ints(&[500]));
        let (every, every_us) = r.measure(component, "every", Vec::new());
        eprintln!(
            "{component}: part {bytes} B; a run reading one key {one} fuel, its tick {one_us} us; a run looping over all {every} fuel, its tick {every_us} us"
        );
        held_to_its_pin(component, 1_000, "one key", one);
        held_to_its_pin(component, 1_000, "every entry", every);
    }
    let problems = r.problems();
    assert!(problems.is_empty(), "{problems:#?}");
    let _ = r.body;
}

/// An int map as it grows: its part, a run reading one key, and a run adding a
/// thousand keys to it, up to the most entries a map holds; then a run adding past
/// that is refused at its write.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn an_int_map_as_it_grows() {
    // The most entries a map in a part holds (the codec's `MAX_LIST_LEN`).
    let most = manifold_engine::component_codec::MAX_LIST_LEN as i64;
    let mut r = Run::boot();
    eprintln!("== rung 10: an int map as it grows ({}) ==", profile());
    let mut held = 0i64;
    for at in [1_000i64, 4_000, 16_000, most - 1_000] {
        assert!(r.fill("scores", held + 1, at, 2_000), "{:#?}", r.problems());
        let (n, bytes) = r.entries("scores");
        assert_eq!(n as i64, at);
        let (one, one_us) = r.measure("scores", "one", ints(&[1]));
        let (add, add_us) = r.measure("scores", "fill", ints(&[at + 1, at + 1_000]));
        held = at + 1_000;
        assert_eq!(r.entries("scores").0 as i64, held, "a thousand added");
        eprintln!(
            "at {at}: part {bytes} B; a one-key run {one} fuel, its tick {one_us} us; adding a thousand {add} fuel, its tick {add_us} us"
        );
        held_to_its_pin("scores, grown", at, "one key", one);
        held_to_its_pin("scores, grown", at, "a thousand more", add);
    }
    assert_eq!(held, most);
    let problems = r.problems();
    assert!(problems.is_empty(), "{problems:#?}");
    // Full: a key reads as before, and a run adding a thousand more is refused at
    // its write (engine D67a): the run fails, nothing of it lands, and the creator
    // is told. (Before, the write landed, 66,536 entries, and the first decoder
    // downstream failed: a part past the cap cannot be sent or saved.)
    let (one, one_us) = r.measure("scores", "one", ints(&[1]));
    let (add, _) = r.measure("scores", "fill", ints(&[held + 1, held + 1_000]));
    let (n, bytes) = r.entries("scores");
    eprintln!(
        "at {held}: part {bytes} B; a one-key run {one} fuel, its tick {one_us} us; adding a thousand more refused at its write ({add} fuel)"
    );
    assert_eq!(n as i64, held, "the refused run changed nothing");
    held_to_its_pin("scores, grown", held, "one key", one);
    let problems = r.problems();
    let said = format!(
        "patina-auction:scores: list length {} exceeds maximum {most}",
        held + 1_000
    );
    assert!(
        problems.len() == 1 && problems[0].contains(&said),
        "{problems:#?}"
    );
}

/// Where a map meets its first limit. Since engine D67a a part is checked at its
/// write, so what a map meets first is the most entries a list or map holds
/// (65,536): a run that would add past it fails at the write and nothing of it
/// lands (on engine `6d2df9a353`, before D67a, it was a run's memory, 64 MiB, at
/// 94,000 wide rows). A map of wide rows (sixteen ints a value) is filled because
/// it reaches a run's memory soonest of the maps here: finding a key looks at every
/// row, so filling n entries takes time growing as n squared. Grown until a run
/// that adds to it is refused, then read again.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn where_a_map_meets_its_first_limit() {
    let mut r = Run::boot();
    eprintln!(
        "== rung 10: a map grown to its first limit ({}) ==",
        profile()
    );
    let mut held = 0i64;
    for upto in [
        10_000i64, 20_000, 40_000, 60_000, 80_000, 100_000, 120_000, 140_000, 160_000, 200_000,
        250_000, 300_000, 400_000,
    ] {
        let filled = r.fill("wides", held + 1, upto, 2_000);
        let (n, bytes) = r.entries("wides");
        if !filled {
            let problems = r.problems();
            eprintln!(
                "the first limit: a run adding to {n} entries ({bytes} B) of {upto} asked; the creator is told: {problems:#?}"
            );
            let (one, _) = r.measure("wides", "one", ints(&[1]));
            let (m, _) = r.entries("wides");
            eprintln!("read again: {m} entries, a one-key run {one} fuel");
            assert_eq!(m, n, "the refused run changed nothing");
            return;
        }
        assert_eq!(n as i64, upto);
        held = upto;
        let (one, _) = r.measure("wides", "one", ints(&[1]));
        eprintln!("asked {upto}: holds {n}, part {bytes} B, a one-key run {one} fuel");
    }
    eprintln!("no limit met up to {held} entries");
}
