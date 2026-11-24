//! Tier 1: `thing.path`, an entity as a path.
//!
//! A `Path` was only ever a placed thing a setting points at. `thing.path` gives an
//! `Entity` as a `Path?`, so a path a game made itself (`world.spawn(@game:trace, at:
//! …)`) can be handed to a follower:
//!
//! - it asks the engine whether the one entity carries `manifold-nav:path`
//!   (`entity.offering-on` by that one component type: no search), and gives the
//!   lasting id the engine names, which is what `follow` hands `brain.follow-path`;
//! - an entity that carries none, or is gone, is `none`, and nothing follows;
//! - asked of an entity spawned in this run, the run fails with the words
//!   docs/limits.md gives ("Spawning"), and the engine is asked nothing;
//! - it is a `Path?`, not a `Path`, it can be kept in a `var`, and client code is
//!   refused it.
//!
//! Not here: `path.points`. The engine gives a mod no way to a path's points.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Trap;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The follower's entity: its handle and its lasting id.
const RUNNER: (u64, u64) = (7, 700);
/// The entity asked for its path: its handle, and the lasting id the test's `Entity`
/// carries, which is deliberately not the one the engine names.
const TRACE: (u64, u64) = (31, 3100);
/// The lasting id the engine names for the trace.
const TRACE_ID: u64 = 4400;

const RUNNER_SRC: &str = "component Runner {
    sync var took = 0
    on use(by: Entity) {
        if let road = by.path {
            entity.PathFollower.follow(road)
            took += 1
        } else {
            took -= 1
        }
    }
}
";

/// What the compiled code asked `entity.offering-on`: the entity, then the component
/// type ids it named.
type Asked = Rc<RefCell<Vec<(u64, Vec<u64>)>>>;
/// What it told `brain.follow-path`: the agent and the path.
type Followed = Rc<RefCell<Vec<(u64, u64)>>>;

/// A host whose `offering-on` answers one row for an entity that `carries` a path
/// (its handle, [`TRACE_ID`], the component asked by) and none otherwise.
fn host(decls: &patina_host::Value, carries: bool) -> (Scripted, Asked, Followed) {
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, decls, RUNNER.0, false);
    let asked: Asked = Rc::default();
    let followed: Followed = Rc::default();
    let into = Rc::clone(&asked);
    h.on("manifold:entity/entity#offering-on", move |cx, args| {
        // (entity, the case of `which`, its two joined values, the return area):
        // `components(list)` is where the list is and how long.
        let (entity, case) = (args[0].i64() as u64, args[1].i32());
        let (at, n) = (args[2].i64() as u32, args[3].i64() as u32);
        assert_eq!(case, 2, "`components` is the third case of `offering-of`");
        let types: Vec<u64> = cx
            .mem
            .read(at, 8 * n)
            .unwrap()
            .chunks(8)
            .map(|c| u64::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let rp = args[4].i32() as u32;
        let mut rows = Vec::new();
        if carries {
            for v in [entity, TRACE_ID, types[0]] {
                rows.extend_from_slice(&v.to_le_bytes());
            }
        }
        into.borrow_mut().push((entity, types));
        // ok(list): where the rows are, and how many.
        cx.list_at(rp, 0, 4, &rows);
        cx.u32(rp + 8, rows.len() as u32 / 24);
        Ok(vec![])
    });
    let into = Rc::clone(&followed);
    h.on("manifold:entity/brain#follow-path", move |cx, args| {
        into.borrow_mut()
            .push((args[0].i64() as u64, args[1].i64() as u64));
        ok(cx, args)
    });
    (h, asked, followed)
}

fn took(run: &mut Run<'_>) -> Option<Vec<u8>> {
    run.host()
        .written(RUNNER.0, part("runner--public"))
        .last()
        .map(|w| w.bytes.clone())
}

/// An entity that carries the engine's path is a path: the engine is asked about
/// that one entity by the one component, and `follow` is handed the lasting id the
/// engine named, as it is handed a setting's.
#[test]
fn an_entity_that_carries_a_path_is_followed() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("r.pta", RUNNER_SRC)]));
    let decls = declared(&backend, &linked);
    let (h, asked, followed) = host(&decls, true);
    let mut run = Run::new(&linked, h);
    run.dispatch("Runner", "use", RUNNER, TRACE).unwrap();
    let path = patina_manifold::decls::type_id("manifold-nav:path");
    assert_eq!(*asked.borrow(), [(TRACE.0, vec![path])]);
    assert_eq!(*followed.borrow(), [(RUNNER.0, TRACE_ID)]);
    assert_eq!(took(&mut run), Some(Bytes::default().int(1).done()));
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    // One entity read, nothing searched.
    assert!(
        run.host()
            .asked("manifold:entity/entity#offering")
            .is_empty()
    );
    assert!(run.host().asked("manifold:entity/entity#all").is_empty());
}

/// One that carries none is `none`: nothing is told to follow, and the run goes on.
#[test]
fn an_entity_that_carries_none_is_none() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("r.pta", RUNNER_SRC)]));
    let decls = declared(&backend, &linked);
    let (h, asked, followed) = host(&decls, false);
    let mut run = Run::new(&linked, h);
    run.dispatch("Runner", "use", RUNNER, TRACE).unwrap();
    assert_eq!(asked.borrow().len(), 1);
    assert!(followed.borrow().is_empty());
    assert_eq!(took(&mut run), Some(Bytes::default().int(-1).done()));
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
}

/// An entity spawned in this run has no handle yet (0): the run fails with the
/// words docs/limits.md gives, the engine is asked nothing, and nothing is kept.
#[test]
fn asked_of_what_was_just_spawned_the_run_fails() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("r.pta", RUNNER_SRC)]));
    let decls = declared(&backend, &linked);
    let (h, asked, followed) = host(&decls, true);
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Runner", "use", RUNNER, (0, TRACE.1));
    assert!(
        matches!(out, Err(Trap::Unreachable { .. })),
        "the run should fail, but: {out:?}"
    );
    let why = run.host().failing.last().expect("a reason was given");
    assert!(
        why.contains("the entity was spawned in this run and exists from the next tick"),
        "{why}"
    );
    assert!(asked.borrow().is_empty() && followed.borrow().is_empty());
    assert_ne!(run.host().journal.last(), Some(&"commit"));
}

/// The errors of a mod of one script, as (code, message).
fn errors(backend: &std::sync::Arc<patina_manifold::Backend>, src: &str) -> Vec<(String, String)> {
    build(backend, &[("p.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code.to_string(), d.message.clone()))
        .collect()
}

/// `thing.path` is a `Path?`: what `world.spawn` gave is asked on a later tick, the
/// path is kept in a `var` and unwrapped before `follow` takes it, and a `Path?` is
/// not a `Path`.
#[test]
fn it_is_a_path_that_may_be_none() {
    let Some(backend) = backend() else { return };
    let kept = "component Lane {
    let trace: Prefab = @game:goblin
    var made: Entity? = none
    var road: Path? = none
    on use(by: Entity) {
        made = world.spawn(trace, at: by.position)
    }
    on touch(by: Entity) {
        if let thing = made { road = thing.path }
        if let r = road { by.PathFollower.follow(r) }
    }
}
";
    assert_eq!(errors(&backend, kept), []);
    let unwrapped = "component Lane {
    on use(by: Entity) {
        entity.PathFollower.follow(by.path)
    }
}
";
    let said = errors(&backend, unwrapped);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(said[0].1.contains("Path?"), "{said:#?}");
}

/// Client code is refused it: whether an entity is a path is the server's to ask.
#[test]
fn client_code_is_refused_it() {
    let Some(backend) = backend() else { return };
    let src = "client component Glow {
    var is_path = false
    on frame(dt: time) {
        if let road = entity.path { is_path = true }
    }
}
";
    let said = errors(&backend, src);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert_eq!(said[0].0, "P0854", "{said:#?}");
}
