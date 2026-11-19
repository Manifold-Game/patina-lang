//! Review finding R6: a watch does not lose a save to a read or a write that failed.
//! It says so once, tries again each second, and keeps comparing later saves with
//! the build the game last received.

mod review_driver_support;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use patina::disk::{MemDisk, Refuse};
use patina::driver::{FixedHost, Outcome, Watcher};
use patina_manifold::Backend;
use review_driver_support::{backend, copy_mod, declared, edit, session_on, withs};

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
fn r6_a_write_that_fails_is_tried_again_and_the_save_is_not_lost() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-counter", &[]);
    let old = w.disk.get("mod/patina_counter.component.wasm").unwrap();
    // The component is held open by something else while a save that changes a
    // part's shape is built.
    w.disk
        .refuse("mod/patina_counter.component.wasm", Refuse::Write, 3);
    edit(
        &w.disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0\n",
        "    sync var clicks = 0\n    sync var best = 0\n",
    );
    let results = w.run(Duration::from_secs(6));
    let failed: Vec<&String> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert_eq!(
        failed,
        ["mod/patina_counter.component.wasm: Access is denied."],
        "said once"
    );
    let built: Vec<&Outcome> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
    assert_eq!(built.len(), 1, "and written when the file is free");
    assert!(built[0].built);
    let new = w.disk.get("mod/patina_counter.component.wasm").unwrap();
    assert!(new != old && Some(&new) == built[0].component.as_ref());
    // The save's shape change is one draft, however often it was tried.
    assert_eq!(
        declared(
            &w.disk,
            "mod/patina_counter.component.wasm",
            "counter--public"
        ),
        (2, true)
    );
    // The build that reached the game is what the next save is compared with: the
    // new var removed again is a var the game has, and loses.
    edit(
        &w.disk,
        "mod/scripts/counter.pta",
        "    sync var best = 0\n",
        "",
    );
    let out = builds(w.run(Duration::from_secs(3)));
    assert_eq!(out.len(), 1);
    assert!(
        out[0].codes().contains(&"P0972"),
        "{:#?}",
        out[0].diagnostics
    );
}

#[test]
fn r6_a_failed_write_leaves_the_reload_check_on_what_the_game_has() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-counter", &[]);
    // The write never succeeds while the var is there.
    w.disk
        .refuse("mod/patina_counter.component.wasm", Refuse::Write, 1000);
    edit(
        &w.disk,
        "mod/scripts/counter.pta",
        "    sync var clicks = 0\n",
        "    sync var clicks = 0\n    sync var best = 0\n",
    );
    let results = w.run(Duration::from_secs(3));
    assert_eq!(results.len(), 1, "said once");
    assert!(results[0].is_err(), "never written");
    w.disk.allow();
    // The author takes the var out again. The game never had it: nothing is lost,
    // and nothing may say so.
    edit(
        &w.disk,
        "mod/scripts/counter.pta",
        "    sync var best = 0\n",
        "",
    );
    let out: Vec<Outcome> = w
        .run(Duration::from_secs(3))
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    assert_eq!(out.len(), 1);
    assert!(out[0].built);
    assert!(
        !out[0].codes().contains(&"P0972"),
        "{:#?}",
        out[0].diagnostics
    );
}

#[test]
fn r6_a_script_that_cannot_be_read_is_tried_again() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-counter", &[]);
    w.disk.refuse("mod/scripts/counter.pta", Refuse::Read, 2);
    edit(
        &w.disk,
        "mod/scripts/counter.pta",
        "\"Ten more!\"",
        "\"Ten more.\"",
    );
    let results = w.run(Duration::from_secs(6));
    let failed = results.iter().filter(|r| r.is_err()).count();
    assert_eq!(
        failed,
        1,
        "said once: {:?}",
        results
            .iter()
            .filter_map(|r| r.as_ref().err())
            .collect::<Vec<_>>()
    );
    let built: Vec<&Outcome> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
    assert_eq!(
        built.len(),
        1,
        "the save is built when the file can be read"
    );
    assert!(built[0].built);
    assert_eq!(built[0].stats.checked, 1, "with the edit in it");
}
