//! Rung 12, stage 6: saves and reloads of a creature's script [H4, H5, M4]. A brain
//! task is never saved: its frames are the engine's, kept in the task's slot while
//! it waits (E2), so a task that waits adds nothing to the component's saved parts,
//! and a save that edits a hook or a task applies live. Code reloaded under a
//! waiting task carries on from where it waited when that wait is still there as
//! it was; when it isn't, the new code alone fails the task (`other`) and the
//! problem says why, as these tests drive it. The engine stops such a task first,
//! on the old code, from the waits the hook declares, so its `defer`s run (engine
//! final list D13).

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_interp::Val;
use patina_interp::creature::{Creature, Drop};
use patina_interp::front::{Compiled, check_with, render};
use patina_interp::world::{Given, TaskStep, World};
use patina_manifold::Backend;
use patina_manifold::package::ShapeLedger;
use patina_sema::Assets;
use review_backend_support::backend;

const FOLDER: &str = "examples/scripts/07-creature-hook";

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The example's catalog, with the magpie's brain and memory files read by the
/// host's places.
fn assets(backend: &Backend) -> Assets {
    let mut assets = Assets::parse(&read("examples/assets.txt"));
    for name in ["magpie.brain.ron", "magpie.memories.ron"] {
        let text = read(&format!("{FOLDER}/{name}"));
        assets.add_brain_data(patina_manifold::brain_defs::read(
            name,
            &text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut assets);
    assets
}

fn magpie() -> String {
    read(&format!("{FOLDER}/magpie.pta"))
}

/// The mod saved over and over, as `patina watch` saves it.
struct Session {
    db: Db,
    ledger: ShapeLedger,
}

impl Session {
    fn new(backend: &Arc<Backend>) -> Self {
        let mut db = Db::new(Arc::clone(backend));
        db.set_assets(assets(backend));
        Session {
            db,
            ledger: ShapeLedger::default(),
        }
    }

    fn save(&mut self, text: &str) -> Build {
        self.db.set_file("scripts/magpie.pta", text.to_string());
        let b = self.db.build("game", &self.ledger);
        assert!(
            b.linked.is_some(),
            "{:#?}",
            b.diagnostics
                .iter()
                .filter(|d| d.is_error())
                .map(|d| format!("{} {}", d.code, d.message))
                .collect::<Vec<_>>()
        );
        self.ledger = b.ledger.clone();
        b
    }
}

/// What the reload check said of a save: (code, message).
fn reload_said(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.code.starts_with("P097"))
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn a_waiting_task_keeps_nothing_in_the_saved_parts() {
    let Some(backend) = backend() else { return };
    // The task with no wait, then with it: the saved parts are the same, and the
    // save that adds the wait applies live.
    let src = magpie();
    let without = src.replace("        wait 0.6s\n", "");
    assert_ne!(without, src);
    let mut s = Session::new(&backend);
    let first = s.save(&without);
    let parts = first.ledger.text();
    let then = s.save(&src);
    assert_eq!(reload_said(&then), []);
    assert_eq!(
        then.ledger.text(),
        parts,
        "no saved field stands behind a waiting task"
    );
}

#[test]
fn a_hook_edit_applies_live() {
    let Some(backend) = backend() else { return };
    let src = magpie();
    let mut s = Session::new(&backend);
    let first = s.save(&src);
    // A score's body and a task's wait edited: the engine relinks the hooks, and
    // nothing saved changes.
    for edited in [
        src.replace("return 0.6", "return 0.7"),
        src.replace("wait 0.6s", "wait 0.8s"),
    ] {
        assert_ne!(edited, src);
        let b = s.save(&edited);
        assert_eq!(reload_said(&b), [], "{edited}");
        assert_eq!(b.ledger.text(), first.ledger.text());
    }
}

// ---- A task waiting while its code changes --------------------------------------

fn compile(backend: &Backend, src: &str) -> Compiled {
    patina_interp::front::with_fail_codes(&backend.hooks.fail_codes);
    let checked = check_with(src, &assets(backend));
    match checked.compiled {
        Some(c) => c,
        None => panic!("{}", render(src, &checked.diagnostics)),
    }
}

/// The magpie paused in `hide_treasure` on the old code, holding a nugget: its
/// frames and wake.
fn paused_on(old: &Compiled) -> (Vec<patina_interp::world::FrameRec>, i64) {
    let mut w = World::new(old);
    // Its nest is set (a placed thing's setting read unset fails the run).
    w.set_var("Magpie", "nest", &[Val::I64(9000)]);
    let creature = Creature::install(&mut w);
    creature.borrow_mut().carry = Some(nugget());
    let hide = qualified(old, "Magpie.hide_treasure");
    match w.task_start(&hide, Given::Nothing).unwrap() {
        TaskStep::Running { frames, wake } => (frames, wake),
        other => panic!("paused at its wait, not {other:?}"),
    }
}

fn nugget() -> Drop {
    Drop {
        handle: 501,
        id: 5011,
        kind: "base:gold_nugget".into(),
        count: 1,
        dropped_by: None,
    }
}

fn qualified(c: &Compiled, name: &str) -> String {
    c.bodies
        .iter()
        .map(|b| b.qualified.clone())
        .find(|q| q == name)
        .unwrap_or_else(|| panic!("no `{name}`"))
}

fn fail(c: &Compiled, name: &str) -> u16 {
    let e = c.prelude.enums.iter().find(|e| e.name == "Fail").unwrap();
    e.cases.iter().position(|x| x == name).unwrap() as u16
}

/// The new code's world, as the reload left the magpie: the nugget in its beak, its
/// nest with room.
fn reloaded(new: &Compiled) -> (World<'_>, std::rc::Rc<std::cell::RefCell<Creature>>) {
    let mut w = World::new(new);
    w.set_var("Magpie", "nest", &[Val::I64(9000)]);
    w.m.host.again = Some(Box::new(|id| (id == 9000).then_some(900)));
    let creature = Creature::install(&mut w);
    {
        let mut m = creature.borrow_mut();
        m.carry = Some(nugget());
        m.nest_room = 4;
    }
    (w, creature)
}

#[test]
fn a_task_carries_on_when_its_wait_is_still_there() {
    let Some(backend) = backend() else { return };
    let src = magpie();
    let old = compile(&backend, &src);
    let (frames, wake) = paused_on(&old);
    // An edit that leaves the wait and what it keeps as they were: the score's.
    let new = compile(&backend, &src.replace("return 0.6", "return 0.7"));
    let (mut w, creature) = reloaded(&new);
    w.m.host.now = wake;
    let hide = qualified(&new, "Magpie.hide_treasure");
    assert_eq!(w.task_resume(&hide, &frames, wake).unwrap(), TaskStep::Done);
    assert_eq!(creature.borrow().nest.len(), 1);
    assert!(w.problems.is_empty());
}

#[test]
fn a_task_whose_wait_changed_fails_and_says_why() {
    let Some(backend) = backend() else { return };
    let src = magpie();
    let old = compile(&backend, &src);
    let (frames, wake) = paused_on(&old);
    for edited in [
        // The wait itself.
        src.replace("wait 0.6s", "wait 0.8s"),
        // What the frame keeps across it: a value more, read after it.
        src.replace(
            "        wait 0.6s\n",
            "        let home = nest.position\n        wait 0.6s\n        entity.look_at(home)\n",
        ),
    ] {
        let new = compile(&backend, &edited);
        let hide = qualified(&new, "Magpie.hide_treasure");
        let (mut w, creature) = reloaded(&new);
        w.m.host.now = wake;
        assert_eq!(
            w.task_resume(&hide, &frames, wake).unwrap(),
            TaskStep::Failed(fail(&new, "other")),
            "{edited}"
        );
        assert_eq!(
            w.problems,
            [
                "`Magpie.hide_treasure` was waiting when its code changed, at a wait the new code doesn't have as it was: it fails (`other`), and the brain chooses again; its `defer`s don't run"
            ]
        );
        // Nothing ran: the nugget is still in its beak, the nest empty.
        let m = creature.borrow();
        assert!(m.carry.is_some() && m.nest.is_empty() && m.ground.is_empty());
        drop(m);
        // Stopped instead, it runs nothing either: the old code's `defer`s are
        // gone with it (E17).
        let (mut w, creature) = reloaded(&new);
        assert!(!w.task_stop(&hide, &frames).unwrap());
        assert!(creature.borrow().ground.is_empty());
    }
}
