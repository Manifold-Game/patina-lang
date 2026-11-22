//! Hot reload as a release gate (criterion 4 of `docs/patina-1.0.md`), native: a save
//! of the largest example, the questbook (`examples/scripts/11-questbook`: 467 lines
//! in five scripts, 71,676 bytes shipped), reaches live code in a running development
//! session (the questbook's rig, one player in it). Each save is timed by its parts:
//!
//! - **build**: the compiler's build of the save, as `patina watch` builds one (the
//!   driver's session over the folder, which reads every input again and writes the
//!   component);
//! - **seen**: how long the engine's code watch took to see the written component.
//!   The file system wakes it, and it takes a save once its files have been still for
//!   20 ms (`manifold_server::code_watch::SETTLE`; Patina decision 747), so this is
//!   that wait and the thread's handoff;
//! - **reload**: the server's step that takes the saved folder (the engine reads it
//!   again, meters and compiles the new component with Cranelift, instantiates it,
//!   migrates the resident state, swaps it in) and runs its tick.
//!
//! Save to live code is the three added up. Every save's must be under a second (the
//! target, `performance-goals.md`, "Iteration"); the medians of all three are gated at
//! what was measured and a tenth, and the three gates must add up to under a second.
//! (Where no file-system watcher starts the engine looks every 500 ms instead; the gate
//! machine has one.)
//!
//! Each save is a new edit (a warning's text, stamped with this run's clock), so its
//! component has never been compiled: the engine's compile cache, in memory and on
//! disk, cannot answer it, as it cannot answer a real edit.
//!
//! Times mean something only at release, the test binary pinned (`taskset -c 0-3`) and
//! the machine held alone: `e2e/manifold/release-gates.sh` runs it so.

mod questbook_rig;
mod support;

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use questbook_rig::*;
use support::{Session, reload};

/// Saves timed per run.
const SAVES: usize = 7;
/// The text each save changes: the end of a warning in `progress.pta`.
const LINE: &str = "of its rewards unclaimed\")";

/// The medians as measured, µs: the build of a save and the reload step. Each is the
/// highest of three runs' medians at release, pinned, the lease alone; the gate is a
/// tenth over, rounded down. 0: not yet set. Measured 2026-11-21 (slice
/// `cf51a64ea5`): builds 15,195, 15,799 and 15,144 µs; reload steps 49,125, 34,985 and
/// 34,894 µs. A reload step takes about 35 ms or about 49 ms, the two in every run, so
/// a run's median may land on either: the measure is the higher.
/// The build re-set 2026-11-21 (batch P, the orchestrator's call under the owner's rule):
/// 15,799 scaled by the code's share only, x 1.06 = 16,747 (gate 18,421). The cost is a
/// decided feature's, not a compiler regression: versioning-1's rename code in the
/// questbook's script (Q7, O5), compiled on every save, about 5%; the compiler about 1.5%
/// at most. An A/B/C at release, pinned, the lease alone, alternating on one machine
/// state (main `c9ad9c2`, batch P's head `76b4258`, that head with main's questbook):
/// main 17,070 and 17,270; the head 18,179 and 18,146; the head with main's questbook
/// 17,075 and 17,518 µs. The machine's drift since the measure (main ~3% higher than it
/// read in batches M-O) stays inside the old headroom.
/// The build re-set in batch U (2026-11-22, the orchestrator's call; release, pinned, the
/// lease alone, no CI; engine bulk-20 `8fa0dbff2c` + `cdb6e0502a`): 22,773, 22,911 and
/// 22,869 µs, the highest taken. The questbook now builds on the base library (rung 18's
/// ladder-on-base 2), and each part was profiled by phase (rung 18's report). A save
/// checked every dependency again, nested, and read every base pack's folder again: 46 ms
/// of 68, fixed (a dependency's surface and another mod's folder are kept while the disk
/// shows all they read as it was). What remains over 16,747 is by design: the build itself
/// is as it was (16.5 ms), and a save looks at the base packs' files for a change (5.7 ms:
/// their folders listed, their files stamped, each once), so a dependency's edit is seen.
const BUILD_US: u64 = 22_911;
const RELOAD_US: u64 = 49_125;
/// The median of the watch's part, µs, measured as the two above. Set in batch W
/// (2026-11-22, Patina decision 747: the file system wakes the engine's code watch, which
/// looked every 500 ms before; engine `dcfb453c23` on bulk-21 `ff15deb6ab`, release,
/// pinned, the lease alone, no CI): 21,163, 21,177 and 21,293 µs, the highest taken. It
/// is the watch's 20 ms settle (`manifold_server::code_watch::SETTLE`) and about 1 ms of
/// handoff; saves were live 76-81 ms after the save (470 ms before).
const SEEN_US: u64 = 21_293;

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

fn gate(measured: u64) -> u64 {
    measured + measured / 10
}

/// `got` held to the gate a tenth over `measured` (none while 0: not yet set).
fn gated(what: &str, got: u64, measured: u64) {
    if measured == 0 {
        eprintln!("gate: {what}: {got} (no gate yet)");
        return;
    }
    eprintln!(
        "gate: {what}: {got} (gate {}, measured {measured})",
        gate(measured)
    );
    assert!(
        got <= gate(measured),
        "{what}: {got} is over its gate {}",
        gate(measured)
    );
}

fn median(mut v: Vec<u64>) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}

fn us(d: Duration) -> u64 {
    d.as_micros() as u64
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_largest_example_is_live_within_a_second_of_a_save() {
    let tmp = tempfile::tempdir().unwrap();
    let dirs = write_all(tmp.path(), Setup::default());
    build_all(&dirs);
    let mut server = serve(&dirs, &tmp.path().join("saves"));
    let mut ada = join(&mut server, "ada");
    step(&mut server, &mut [&mut ada], 20);

    // The watch's session over the questbook's folder, as `patina watch` holds one.
    // Its first build reads everything; a save is built in a session already open.
    let with = dirs.quests_with();
    let mut session = Session::open(&dirs.quests, &with);
    let first = session
        .build()
        .unwrap_or_else(|e| panic!("the questbook compiles: {e:#?}"));
    if first.wrote {
        // The same code written again: let the watch take it before timing, whatever
        // the engine makes of the same code.
        let (answer, _) = reload::answer(&mut server, QUESTS, |s| {
            s.step_with(&mut [&mut ada.client], 1).unwrap();
        });
        eprintln!("the first build, the same code again: {answer:?}");
    }

    // A plain step with the player: what the reload step is beside.
    let plain = median(
        (0..20)
            .map(|_| {
                let t = Instant::now();
                step(&mut server, &mut [&mut ada], 1);
                us(t.elapsed())
            })
            .collect(),
    );

    let original = session.file("progress.pta");
    assert!(original.contains(LINE), "progress.pta holds `{LINE}`");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let (mut builds, mut seens, mut reloads, mut lives) = (vec![], vec![], vec![], vec![]);
    let mut size = 0;
    for i in 0..SAVES {
        let edited = original.replacen(
            LINE,
            &format!("of its rewards unclaimed (edit {stamp}-{i})\")"),
            1,
        );
        let saved = session
            .save("progress.pta", &edited)
            .unwrap_or_else(|e| panic!("save {i} compiles: {e:#?}"));
        assert!(saved.wrote, "save {i} wrote a new component");
        size = saved.size;
        let seen = reload::staged(&mut server);
        let before = reload::code_of(&mut server, QUESTS);
        let t = Instant::now();
        step(&mut server, &mut [&mut ada], 1);
        let took = t.elapsed();
        assert_ne!(
            reload::code_of(&mut server, QUESTS),
            before,
            "save {i} reloaded in its step: {:#?}",
            server.warnings()
        );
        let live = saved.took + seen + took;
        eprintln!(
            "save {i}: build {} µs, seen {} ms, reload step {} µs: live {} ms after the save",
            us(saved.took),
            seen.as_millis(),
            us(took),
            live.as_millis()
        );
        assert!(
            live < Duration::from_secs(1),
            "save {i} was live {} ms after it: over a second",
            live.as_millis()
        );
        builds.push(us(saved.took));
        seens.push(us(seen));
        reloads.push(us(took));
        lives.push(us(live));
        // The game runs a moment between saves.
        step(&mut server, &mut [&mut ada], 10);
    }
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no script problems: {problems:#?}");

    let build = median(builds.clone());
    let reload = median(reloads.clone());
    let range = |v: &[u64]| (*v.iter().min().unwrap(), *v.iter().max().unwrap());
    eprintln!(
        "hot reload ({}), the questbook ({size} bytes, with names): build median {build} µs {:?}; \
         reload step median {reload} µs {:?} (a plain step {plain} µs); seen median {} µs {:?}; \
         save to live median {} µs {:?}",
        profile(),
        range(&builds[..]),
        range(&reloads[..]),
        median(seens.clone()),
        range(&seens[..]),
        median(lives.clone()),
        range(&lives[..]),
    );
    gated("the build of a save, µs (median)", build, BUILD_US);
    gated("the reload step, µs (median)", reload, RELOAD_US);
    gated(
        "the watch seeing a save, µs (median)",
        median(seens.clone()),
        SEEN_US,
    );
    if BUILD_US > 0 && RELOAD_US > 0 && SEEN_US > 0 {
        let sum = gate(BUILD_US) + gate(SEEN_US) + gate(RELOAD_US);
        eprintln!("gate: the three gates: {sum} µs (under 1,000,000)");
        assert!(
            sum < 1_000_000,
            "the three gates add up to {sum} µs: a save could be live after a second"
        );
    }
    server.shutdown().unwrap();
    drop(tmp);
}
