//! Review finding R4: a watch builds a save once its files are still, does not take
//! a script that is empty or gone for a moment as the save, and warns when a save
//! removes a component.

mod review_driver_support;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use patina::disk::MemDisk;
use patina::driver::{FixedHost, Outcome, Watcher};
use patina_manifold::Backend;
use review_driver_support::{backend, copy_mod, edit, session_on, withs};

const TICK: Duration = Duration::from_millis(100);

struct Watch {
    disk: Rc<MemDisk>,
    watcher: Watcher,
    now: Duration,
}

impl Watch {
    fn start(backend: &Arc<Backend>, name: &str, with: &[&'static str]) -> Self {
        let disk = Rc::new(MemDisk::new());
        copy_mod(&disk, name, "mod");
        for w in with {
            copy_mod(&disk, w, &format!("with/{w}"));
        }
        let host = Rc::new(FixedHost::new(Arc::clone(backend)));
        let mut s = session_on(&disk, &host, &withs(with));
        let first = s.build(true, false).unwrap();
        assert!(first.built, "{:#?}", first.diagnostics);
        disk.take_written();
        Watch {
            disk,
            watcher: Watcher::new(s),
            now: Duration::ZERO,
        }
    }

    /// One poll, a tenth of a second on.
    fn poll(&mut self) -> Option<Result<Outcome, String>> {
        self.now += TICK;
        self.watcher.poll(self.now)
    }

    /// Poll every tenth of a second for `time`; everything a poll said.
    fn run(&mut self, time: Duration) -> Vec<Result<Outcome, String>> {
        let end = self.now + time;
        let mut out = Vec::new();
        while self.now < end {
            out.extend(self.poll());
        }
        out
    }
}

fn builds(results: Vec<Result<Outcome, String>>) -> Vec<Outcome> {
    results.into_iter().map(|r| r.expect("a build")).collect()
}

#[test]
fn r4_a_save_is_built_once_its_files_are_still() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    // One save of two files, a poll apart: the caller first, then what it calls.
    // Built in between, the mod has an error.
    edit(
        &w.disk,
        "mod/scripts/locked_door.pta",
        "            hinge.toggle()\n",
        "            hinge.swing()\n",
    );
    assert!(w.poll().is_none(), "seen changing: not built yet");
    edit(
        &w.disk,
        "mod/scripts/hinge.pta",
        "pub fn toggle()",
        "pub fn swing()",
    );
    edit(
        &w.disk,
        "mod/scripts/locked_door.pta",
        "            hinge.toggle()\n",
        "            hinge.swing()\n",
    );
    assert!(w.poll().is_none(), "still changing");
    let out = builds(w.run(Duration::from_secs(1)));
    assert_eq!(out.len(), 1, "one build for the save");
    assert!(out[0].built, "{:#?}", out[0].diagnostics);
}

#[test]
fn r4_a_script_empty_for_a_moment_is_not_the_save() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    let component = w.disk.get("mod/patina_door.component.wasm").unwrap();
    let whole = w.disk.text("mod/scripts/door_log.pta").unwrap();
    // An editor that empties the file, then writes it, half a second later.
    w.disk.put("mod/scripts/door_log.pta", "");
    assert!(
        w.run(Duration::from_millis(500)).is_empty(),
        "not built empty"
    );
    w.disk.put("mod/scripts/door_log.pta", &whole);
    let out = builds(w.run(Duration::from_secs(3)));
    assert_eq!(out.len(), 1);
    assert!(out[0].built);
    assert!(out[0].raw.is_empty(), "{:#?}", out[0].diagnostics);
    assert!(
        w.disk.get("mod/patina_door.component.wasm").unwrap() == component,
        "the game never saw a component without DoorLog"
    );
    assert!(w.disk.take_written().is_empty(), "nothing was written");

    // The same for a file that is gone for a moment (deleted, then renamed into
    // place).
    w.disk.remove("mod/scripts/door_log.pta");
    assert!(
        w.run(Duration::from_millis(500)).is_empty(),
        "not built without it"
    );
    w.disk.put("mod/scripts/door_log.pta", &whole);
    let out = builds(w.run(Duration::from_secs(3)));
    assert_eq!(out.len(), 1);
    assert!(w.disk.take_written().is_empty(), "nothing was written");
}

#[test]
fn r4_a_script_left_empty_is_built_after_a_second_and_says_what_is_lost() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    w.disk.put("mod/scripts/door_log.pta", "");
    assert!(w.run(Duration::from_millis(900)).is_empty(), "it waits");
    let out = builds(w.run(Duration::from_secs(2)));
    assert_eq!(out.len(), 1, "then it is the save");
    assert!(out[0].built);
    let warning = out[0]
        .raw
        .iter()
        .find(|d| d.code == "P0972")
        .unwrap_or_else(|| panic!("a warning: {:#?}", out[0].diagnostics));
    assert_eq!(
        warning.message,
        "this save removes the component `DoorLog`: every entity that has one loses it, and its `openings` with it"
    );
    assert!(!warning.is_error());
}
