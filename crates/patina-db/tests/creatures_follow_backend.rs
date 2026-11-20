//! Creatures, batch 1 (`specs/creatures-1.md`) on Manifold: the glue each new
//! creature member lowers to, and none where a mod doesn't use it.
//!
//! - `brain.activity`, `brain.target` and `brain.keep_awake = …` call
//!   `brain.activity`, `brain.target` and `brain.set-keep-awake`;
//! - `on brain.activity_changed` and `on brain.target_changed` dispatch their
//!   entity events;
//! - a memory of a tick or of a list of entities is written as its kind declares
//!   (`recall.tick`, `remember.list3`), whatever its values' flat types;
//! - an `emit` of an event a brain hears (`Event([Script("spooked")])`) raises the
//!   brain's signal too; an event no brain hears raises none.
//!
//! Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_manifold::{Backend, Linked};
use patina_sema::Assets;
use review_backend_support::*;

const BRAIN: &str = r#"Brain(
    id: "game:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "game:seen", filter: Unreserved)],
    memories: ["game:seen", "game:flock", "game:fed"],
    impulses: [(on: Event([Script("spooked")]), activity: Some("game:rest"), rank: 4)],
    kind: Some(Full(activities: [
        (id: "game:take", tree: "game:take_tree", rank: Fixed(2), targets: Memory("game:seen")),
        (id: "game:rest", tree: "game:take_tree", rank: Fixed(1), targets: None),
    ])),
)
StateTree(id: "game:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Memory("game:seen"), stop_within: 1.0)]))
"#;

const MEMORIES: &str = r#"[
    MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "game:flock", value: EntityList(3)),
    MemoryKind(id: "game:fed", value: Tick),
]"#;

const BIRD: &str = "component Bird {
    needs brain: Brain
    var took = false
    var fled = 0
    fn busy() -> bool {
        return brain.activity == @game:take && brain.target != none
    }
    fn rouse() {
        brain.keep_awake = true
    }
    fn gather(a: Entity, b: Entity) {
        brain.remember(@game:flock, value: [a, b])
        brain.remember(@game:fed, value: 0s)
    }
    fn hungry() -> float {
        let ago = brain.recall(@game:fed) ?? 1h
        let flock = brain.recall(@game:flock) ?? []
        if flock.count > 2 { return 0.0 }
        return ago / 1s
    }
    fn scare() {
        emit spooked()
        emit calm()
    }
    on brain.activity_changed(from: Activity?, to: Activity?) {
        took = to == @game:take
    }
    on brain.target_changed(from: Entity?, to: Entity?) {
        fled += 1
    }
    event spooked()
    event calm()
}
";

fn bird(backend: &Arc<Backend>, src: &str, brain: &str) -> Linked {
    let mut a: Assets = assets();
    for (file, text) in [("bird.brain.ron", brain), ("bird.memories.ron", MEMORIES)] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    linked(build_with(backend, &[("bird.pta", src)], a))
}

fn has(linked: &Linked, name: &str) -> bool {
    linked.pir.function(name).is_some()
}

/// How many places of the module's other functions name `f`: its calls.
fn calls_of(linked: &Linked, f: &str) -> usize {
    linked
        .pir
        .functions
        .iter()
        .filter(|g| g.name != f)
        .map(|g| patina_ir::print::function(g).matches(f).count())
        .sum()
}

#[test]
fn each_member_lowers_to_its_glue() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend, BIRD, BRAIN);
    for name in [
        "patina.host.brain.activity",
        "patina.host.brain.target",
        "patina.host.brain.keep_awake",
        "patina.host.brain.remember.list3",
        "patina.host.brain.remember.tick",
        "patina.host.brain.recall.list3",
        "patina.host.brain.recall.tick",
        "patina.host.brain.raise_event",
        "patina.dispatch.Bird.activity_changed",
        "patina.dispatch.Bird.target_changed",
    ] {
        assert!(has(&linked, name), "no `{name}`");
    }
    // Only the event the brain hears raises its signal: one call.
    assert_eq!(calls_of(&linked, "patina.host.brain.raise_event"), 1);
}

#[test]
fn a_mod_that_uses_none_has_none() {
    let Some(backend) = backend() else { return };
    let src = "component Bird {
    needs brain: Brain
    fn scare() {
        emit calm()
    }
    event calm()
}
";
    let brain = BRAIN.replace(
        "    impulses: [(on: Event([Script(\"spooked\")]), activity: Some(\"game:rest\"), rank: 4)],\n",
        "",
    );
    assert!(!brain.contains("impulses"));
    let linked = bird(&backend, src, &brain);
    for f in &linked.pir.functions {
        assert!(
            !f.name.starts_with("patina.host.brain.") && !f.name.contains("_changed"),
            "`{}`",
            f.name
        );
    }
}
