//! A development session with a provider and the mods that depend on it [X6; Q40,
//! the owner's decision, 2026-12-05]: an edit to the provider is checked against
//! each dependent. One that breaks a dependent is refused with the errors at its
//! call sites and nothing written, so the game keeps the last code that compiled;
//! one that changes nothing a dependent uses swaps the provider in alone; one that
//! changes what a dependent is built with writes both, which the engine swaps
//! together.

mod review_driver_support;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
use review_driver_support::{backend, edit};

const GAUGE: &str = "pub component Gauge {
    var level = 0

    pub fn level_now() -> int => level

    pub fn fill(n: int) {
        level += n
    }
}
";

const READER: &str = "component Reader {
    var seen = 0

    on use(by: Player with Gauge) {
        by.Gauge.fill(n: 2)
        seen = by.Gauge.level_now()
    }
}
";

const PROVIDER: &str = "mod/gauges.component.wasm";
const DEPENDENT: &str = "dep/reader.component.wasm";

fn disk() -> Rc<MemDisk> {
    let disk = Rc::new(MemDisk::new());
    disk.put(
        "mod/mod.toml",
        "[package]\nid = \"gauges\"\nversion = \"0.1.0\"\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    disk.put("mod/scripts/gauge.pta", GAUGE);
    disk.put(
        "dep/mod.toml",
        "[package]\nid = \"reader\"\nversion = \"0.1.0\"\n\n[deps]\ngauges = \"^0.1\"\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    disk.put("dep/scripts/reader.pta", READER);
    disk
}

#[test]
fn a_provider_edit_is_checked_against_its_dependents_and_refused_at_their_call_sites() {
    let Some(backend) = backend() else { return };
    let disk = disk();
    let host = Rc::new(FixedHost::new(backend));
    let shared = || Rc::clone(&disk) as Rc<dyn Disk>;
    let mut provider =
        Session::open(shared(), Rc::clone(&host) as _, Path::new("mod"), &[]).unwrap();
    let mut dependents = vec![
        Session::open(
            shared(),
            Rc::clone(&host) as _,
            Path::new("dep"),
            &[PathBuf::from("mod")],
        )
        .unwrap(),
    ];
    let out = provider.build_with_dependents(&mut dependents).unwrap();
    assert!(out.built, "{:#?}\n{:#?}", out.diagnostics, out.notes);
    let (gauges, reader) = (disk.get(PROVIDER).unwrap(), disk.get(DEPENDENT).unwrap());

    // A body changed, and nothing a dependent uses: the provider swaps in alone.
    edit(
        &disk,
        "mod/scripts/gauge.pta",
        "level += n",
        "level += n * 2",
    );
    let out = provider.build_with_dependents(&mut dependents).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_ne!(disk.get(PROVIDER).unwrap(), gauges);
    assert_eq!(
        disk.get(DEPENDENT).unwrap(),
        reader,
        "the dependent is untouched"
    );
    assert!(out.notes.is_empty(), "{:#?}", out.notes);
    let gauges = disk.get(PROVIDER).unwrap();

    // A parameter renamed that the dependent names: refused, the error at the
    // dependent's call, and neither component written.
    edit(
        &disk,
        "mod/scripts/gauge.pta",
        "fill(n: int)",
        "fill(amount: int)",
    );
    edit(
        &disk,
        "mod/scripts/gauge.pta",
        "level += n * 2",
        "level += amount",
    );
    let out = provider.build_with_dependents(&mut dependents).unwrap();
    assert!(!out.built);
    assert!(
        out.raw
            .iter()
            .any(|d| d.is_error() && d.file == "scripts/reader.pta"),
        "{:#?}",
        out.diagnostics
    );
    assert!(
        out.notes
            .iter()
            .any(|n| n.starts_with("patina: reader uses gauges and no longer compiles against it")),
        "{:#?}",
        out.notes
    );
    assert!(
        out.summary
            .starts_with("patina: this gauges breaks reader, which use it; nothing written"),
        "{}",
        out.summary
    );
    assert_eq!(
        disk.get(PROVIDER).unwrap(),
        gauges,
        "the game keeps the last provider"
    );
    assert_eq!(disk.get(DEPENDENT).unwrap(), reader);

    // The dependent's call follows the edit: both build, and the dependent, built
    // with what it now calls, is written to swap in with the provider.
    edit(
        &disk,
        "dep/scripts/reader.pta",
        "fill(n: 2)",
        "fill(amount: 2)",
    );
    let out = provider.build_with_dependents(&mut dependents).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_ne!(disk.get(PROVIDER).unwrap(), gauges);
    assert_ne!(disk.get(DEPENDENT).unwrap(), reader);
    assert!(
        out.notes
            .iter()
            .any(|n| n.starts_with("patina: reader built again against it")),
        "{:#?}",
        out.notes
    );
}
