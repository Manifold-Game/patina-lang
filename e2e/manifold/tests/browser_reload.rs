//! Hot reload as a release gate (criterion 4 of `docs/patina-1.0.md`), in the browser:
//! a save of the grapple with its rope (the largest example a browser runs; its
//! browser artifact is about 13,500 bytes) reaches a browser player's page in a running
//! development session. The session is `browser_dev.rs`'s: the grapple as a dev mod,
//! served by the engine's harness host, a headless muted page on the no-game page
//! joined to it. `e2e/browser/reload.mjs` asks for each save (`SAVE <n>`) and watches
//! the page from inside it; this test builds each save as `patina watch` builds one and
//! answers `SAVED <build µs>`. Each save, timed by its parts:
//!
//! - **build**: the compiler's build of the save;
//! - **announced**: from the save to the page hearing the server announce the reload.
//!   The harness host's code watch looks every 500 ms, so this is 0 to 500 ms
//!   whatever the code, plus the host's reload: printed, never held to a measure;
//! - **the page's work**: what the page itself measures (`reloadCosts`): from the
//!   fetched artifact to its instantiated code (the check, the glue generated in the
//!   page's worker, the jco instantiation), wall time on the page's main thread.
//!   Gated: the median at what was measured and a tenth (see [`PAGE_US`]);
//! - **announced to live**: from the announcement to the page running the new code
//!   (the artifact's fetch, the page's work, and the wait for tick boundaries, which
//!   comes and goes by up to two ticks): printed.
//!
//! Save to live code (the save to the page's swap) must be under a second every
//! time: the target, `performance-goals.md`, "Iteration". Each save is a new edit
//! (the rope's sag, a value of this run's own), so no compile cache answers it.
//!
//! A release gate, pinned like `browser_load.rs`: it needs what
//! `e2e/browser/build-bundle.sh` builds, and Node.

mod browser_support;
mod publish_support;
mod support;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use browser_support::{PACK, body_pack, pack_data, web_engine};
use publish_support::standins;
use support::{Session, copy_sources, repo};

/// Saves timed per run: the page's work comes and goes from save to save (each run
/// has a floor of about 50 ms and saves above it up to twice that), so its median
/// wants more saves than native's.
const SAVES: usize = 15;
/// The text each save changes in `grapple_rope.pta`.
const SAG: &str = "sag: sag)";

/// The page's work, median, as measured, µs: the highest run's median at release,
/// pinned, the lease alone; the gate is a tenth over, rounded down. The page measures
/// in whole milliseconds. 0: not yet set.
///
/// Measured 2026-11-21 (slice `cf51a64ea5`, headless Chromium 149), seven runs: 66,
/// 68, 75 and 93 ms at seven saves a run, then 67, 78 and 60 ms at fifteen. Runs' medians
/// spread wider than a tenth (the cause isn't found: the page's frames held 16.7 ms
/// throughout, so its work does not wait behind long frames), so the measure is the
/// highest of all seven, and the gate catches a regression of about a third over a
/// typical run, not a tenth. The engine timing the page's own work without the waits
/// of its main thread would make a tighter gate possible.
const PAGE_US: u64 = 93_000;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// `name`'s number in `row`, or none where the row holds `null`.
fn field_or_null(row: &str, name: &str) -> Option<f64> {
    let key = format!("\"{name}\":");
    let at = row.find(&key)? + key.len();
    let rest = &row[at..];
    let end = rest.find([',', '}'])?;
    rest[..end].trim().parse().ok()
}

fn field(row: &str, name: &str) -> f64 {
    let key = format!("\"{name}\":");
    let at = row
        .find(&key)
        .unwrap_or_else(|| panic!("`{name}` in {row}"))
        + key.len();
    let rest = &row[at..];
    let end = rest.find([',', '}']).unwrap();
    rest[..end]
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("`{name}` in {row}"))
}

#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn its_saves_are_live_in_the_browser_within_a_second() {
    let tree = web_engine();
    let tmp = tempfile::tempdir().unwrap();
    let stage = tmp.path().join("stage");
    std::fs::create_dir_all(&stage).unwrap();

    // The dev mod, as `browser_dev.rs` builds it: the grapple's folder with the
    // example's rope, built with its names, as `patina watch` builds it.
    let dir = tmp.path().join("patina-grapple");
    copy_sources("patina-grapple", &dir);
    std::fs::copy(
        repo().join("examples/scripts/08-grapple/grapple_rope.pta"),
        dir.join("scripts/grapple_rope.pta"),
    )
    .unwrap();
    // Built on base-logic's Cooldown and base-player's Pull (ladder-on-base).
    let mut session = Session::open(
        &dir,
        &publish_support::deps_of(
            publish_support::EXAMPLES
                .iter()
                .find(|e| e.id == "patina-grapple")
                .unwrap(),
        ),
    );
    let grapple = session.file("grapple.pta");
    session
        .save("grapple.pta", &grapple)
        .expect("the grapple and its rope compile");
    let rope = session.file("grapple_rope.pta");
    assert!(rope.contains(SAG), "grapple_rope.pta holds `{SAG}`");

    pack_data(
        &standins().join("mod.toml"),
        &stage.join("base-standins.mod"),
    );
    // The base packs the grapple builds on, as a game installs them (ladder-on-base).
    publish_support::stage_base_packs(
        tmp.path(),
        publish_support::EXAMPLES
            .iter()
            .find(|e| e.id == "patina-grapple")
            .unwrap()
            .base,
        &stage,
    );
    let body = tmp.path().join(PACK);
    body_pack(&body);
    pack_data(&body.join("mod.toml"), &stage.join(format!("{PACK}.mod")));

    // A sag of this run's own for each save: 0.1000 to 0.9996, never the same twice
    // in a run, nor (but by a thousandth's chance) the last run's.
    let own = 100
        + (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            % 900) as u64;

    let mut node = Command::new("node")
        .arg(repo().join("e2e/browser/reload.mjs"))
        .arg(&tree)
        .arg(&stage)
        .arg(&dir)
        .arg(SAVES.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs");
    let mut to_node = node.stdin.take().unwrap();
    let from_node = BufReader::new(node.stdout.take().unwrap());
    let mut rows = Vec::new();
    for line in from_node.lines() {
        let line = line.unwrap();
        println!("{line}");
        if let Some(row) = line.strip_prefix("RELOAD ") {
            rows.push(row.to_string());
            continue;
        }
        let Some(n) = line.strip_prefix("SAVE ") else {
            continue;
        };
        let n: u64 = n.trim().parse().unwrap();
        let edited = rope.replacen(SAG, &format!("sag: 0.{own}{n})"), 1);
        let answer = match session.save("grapple_rope.pta", &edited) {
            Ok(saved) => {
                assert!(saved.wrote, "save {n} wrote a new component");
                format!("SAVED {}", saved.took.as_micros())
            }
            Err(errors) => format!("FAILED {}", errors.join(" | ")),
        };
        writeln!(to_node, "{answer}").unwrap();
    }
    assert!(
        node.wait().unwrap().success(),
        "e2e/browser/reload.mjs failed"
    );
    assert_eq!(rows.len(), SAVES, "every save timed");

    let col = |name: &str| rows.iter().map(|r| field(r, name)).collect::<Vec<f64>>();
    let builds = col("buildUs");
    let announced = col("announcedMs");
    let live = col("liveMs");
    let between = col("announcedToLiveMs");
    let page = col("pageMs");
    for (n, l) in live.iter().enumerate() {
        // Live is measured from the save's answer; the build came before it.
        let total = l + builds[n] / 1000.0;
        assert!(
            total < 1000.0,
            "save {n} was live in the page {total:.0} ms after it: over a second"
        );
    }
    let range = |v: &[f64]| {
        (
            v.iter().cloned().fold(f64::MAX, f64::min),
            v.iter().cloned().fold(f64::MIN, f64::max),
        )
    };
    eprintln!(
        "hot reload in the browser (the grapple, {} artifact bytes): build median {:.0} µs {:?}; \
         announced median {:.0} ms {:?}; announced to live median {:.0} ms {:?}; \
         the page's work median {:.0} ms {:?}; save to live median {:.0} ms {:?}",
        field(&rows[0], "bytes"),
        median(builds.clone()),
        range(&builds[..]),
        median(announced.clone()),
        range(&announced[..]),
        median(between.clone()),
        range(&between[..]),
        median(page.clone()),
        range(&page[..]),
        median(live.clone()),
        range(&live[..]),
    );
    // The page's frames during each reload (its work waits behind them).
    let frames: Vec<f64> = rows
        .iter()
        .filter_map(|r| field_or_null(r, "frameMs"))
        .collect();
    let longest = rows
        .iter()
        .filter_map(|r| field_or_null(r, "frameMaxMs"))
        .fold(0.0, f64::max);
    if !frames.is_empty() {
        eprintln!(
            "the page's frames during the reloads: median {:.1} ms {:?}, the longest {longest:.0} ms",
            median(frames.clone()),
            range(&frames[..]),
        );
    }
    let got = (median(page) * 1000.0) as u64;
    if PAGE_US == 0 {
        eprintln!("gate: the page's work, µs (median): {got} (no gate yet)");
    } else {
        let gate = PAGE_US + PAGE_US / 10;
        eprintln!("gate: the page's work, µs (median): {got} (gate {gate}, measured {PAGE_US})");
        assert!(
            got <= gate,
            "the page's work: {got} µs is over its gate {gate}"
        );
    }
}
