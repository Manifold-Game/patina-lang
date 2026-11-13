//! Review finding R3: `patina watch` builds from what the folder holds now, whatever
//! changed: `mod.toml`'s permissions, the data and `assets.txt` of the mod and of
//! each `--with` mod, and the host bundle. After each save the watch's component is
//! the one a fresh build of the same folder gives.

mod review_driver_support;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use patina::disk::MemDisk;
use patina::driver::{FixedHost, Outcome, Watcher};
use patina_manifold::Backend;
use review_driver_support::{backend, copy_mod, edit, session, session_on, withs};

const TICK: Duration = Duration::from_millis(100);

/// A watch over `name` (with the mods `with`), its first build done.
struct Watch {
    disk: Rc<MemDisk>,
    host: Rc<FixedHost>,
    backend: Arc<Backend>,
    with: Vec<&'static str>,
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
        Watch {
            disk,
            host,
            backend: Arc::clone(backend),
            with: with.to_vec(),
            watcher: Watcher::new(s),
            now: Duration::ZERO,
        }
    }

    /// Poll every tenth of a second for `time`; every build that happened.
    fn run(&mut self, time: Duration) -> Vec<Outcome> {
        let mut out = Vec::new();
        let end = self.now + time;
        while self.now < end {
            self.now += TICK;
            if let Some(r) = self.watcher.poll(self.now) {
                out.push(r.expect("the build ran"));
            }
        }
        out
    }

    /// The one build the watch makes of the save just made.
    fn saved(&mut self) -> Outcome {
        let mut builds = self.run(Duration::from_secs(3));
        assert_eq!(builds.len(), 1, "one build for one save");
        builds.pop().unwrap()
    }

    /// What a fresh `patina check` of the folder gives.
    fn fresh(&self) -> Outcome {
        let mut s = session(&self.disk, &self.backend, &withs(&self.with));
        s.build(false, false).unwrap()
    }

    /// The watch's last build is what a fresh build of the folder gives, and the
    /// component on the disk is that one.
    fn agrees(&self, watched: &Outcome) {
        let fresh = self.fresh();
        assert_eq!(watched.built, fresh.built);
        let strip = |o: &Outcome| -> Vec<String> {
            o.raw
                .iter()
                .zip(&o.diagnostics)
                .filter(|(d, _)| !d.code.starts_with("P097"))
                .map(|(_, text)| text.clone())
                .collect()
        };
        assert_eq!(strip(watched), strip(&fresh));
        assert!(
            watched.component == fresh.component,
            "the watch's component is not a fresh build's"
        );
    }
}

#[test]
fn a_watch_with_nothing_to_do_builds_nothing() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    assert!(w.run(Duration::from_secs(5)).is_empty());
    // A mod whose build writes data it then reads (an amount's kind) settles too.
    let mut w = Watch::start(&backend, "patina-coin", &["test-patina"]);
    let extra = w.run(Duration::from_secs(5));
    assert!(extra.len() <= 1, "at most the build that sees the new data");
    assert!(w.run(Duration::from_secs(5)).is_empty());
    w.disk.take_written();
    assert!(w.run(Duration::from_secs(2)).is_empty());
    assert!(w.disk.take_written().is_empty(), "and writes nothing");
}

#[test]
fn r3_permissions_changed_in_mod_toml_reach_the_next_build() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    let before = w.disk.get("mod/patina_door.component.wasm").unwrap();
    edit(
        &w.disk,
        "mod/mod.toml",
        "uses = [\"gameplay.presentation\", \"entity.others\"]",
        "uses = [\"gameplay.presentation\"]",
    );
    let out = w.saved();
    assert!(out.built, "{:#?}", out.diagnostics);
    w.agrees(&out);
    let after = w.disk.get("mod/patina_door.component.wasm").unwrap();
    assert!(after != before, "the component declares other permissions");
    assert!(Some(after) == out.component);
    // And a body edit after it still builds with the new permissions.
    edit(
        &w.disk,
        "mod/scripts/locked_door.pta",
        "\"It's locked.\"",
        "\"It is locked.\"",
    );
    let out = w.saved();
    w.agrees(&out);
}

#[test]
fn r3_a_data_file_added_or_removed_reaches_the_next_build() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    // A new item of the mod's own, then a script that names it.
    w.disk.put(
        "mod/data/items/keys.ron",
        "[\n    ItemKind(id: \"patina-door:silver_key\", components: {}),\n]\n",
    );
    edit(
        &w.disk,
        "mod/scripts/locked_door.pta",
        "@test:brass_key",
        "@patina-door:silver_key",
    );
    let out = w.saved();
    assert!(out.built, "{:#?}", out.diagnostics);
    w.agrees(&out);
    // The item goes away: the script no longer compiles.
    w.disk.remove("mod/data/items/keys.ron");
    let out = w.saved();
    assert!(!out.built);
    assert!(out.codes().contains(&"P0601"), "{:#?}", out.diagnostics);
    w.agrees(&out);
}

#[test]
fn r3_a_with_mods_data_and_assets_txt_reach_the_next_build() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    // The other mod loses the key the door names.
    let keys = "with/test-patina/data/items/keys.ron";
    let text = w.disk.text(keys).unwrap();
    w.disk
        .put(keys, text.replace("test:brass_key", "test:bronze_key"));
    let out = w.saved();
    assert!(!out.built);
    assert!(out.codes().contains(&"P0601"), "{:#?}", out.diagnostics);
    w.agrees(&out);
    // An `assets.txt` that appears beside the mod names it again.
    w.disk.put("mod/assets.txt", "item test:brass_key\n");
    let out = w.saved();
    assert!(out.built, "{:#?}", out.diagnostics);
    w.agrees(&out);
}

#[test]
fn r3_a_host_bundle_that_changes_is_read_again() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-counter", &[]);
    assert_eq!(w.host.reads(), 1);
    assert!(w.run(Duration::from_secs(3)).is_empty());
    assert_eq!(w.host.reads(), 1, "an unchanged bundle is not read again");
    w.host.touch();
    let out = w.saved();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(w.host.reads(), 2);
    assert_eq!(out.notes, ["patina: the host bundle changed; read again"]);
    assert_eq!(
        out.stats.checks_reused, 0,
        "nothing of the old host is kept"
    );
}

#[test]
fn a_script_added_or_removed_reaches_the_next_build() {
    let Some(backend) = backend() else { return };
    let mut w = Watch::start(&backend, "patina-door", &["test-patina"]);
    w.disk.put(
        "mod/scripts/bell.pta",
        "component Bell {\n    sync var rings = 0\n    on use(by: Player) {\n        rings += 1\n    }\n}\n",
    );
    let out = w.saved();
    assert!(out.built, "{:#?}", out.diagnostics);
    w.agrees(&out);
    w.disk.remove("mod/scripts/bell.pta");
    let out = w.saved();
    assert!(out.built, "{:#?}", out.diagnostics);
    w.agrees(&out);
}
