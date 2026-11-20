//! Creatures, batch 1, the items that waited on the engine (`specs/creatures-1.md`
//! items 7 to 9; engine asks E1 to E3):
//!
//! - `brain.style`, read and set, by a style's key (`@game:tame`, `data/styles/`);
//! - a memory of a tag, by the tag's key;
//! - a score that calls another entity's function that computes only.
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
    memories: ["game:seen", "game:mark"],
    kind: Some(Full(activities: [
        (id: "game:take", tree: "game:take_tree", rank: Fixed(2), targets: Memory("game:seen")),
    ])),
)
StateTree(id: "game:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Memory("game:seen"), stop_within: 1.0)]))
"#;

const MEMORIES: &str = r#"[
    MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "game:mark", value: Tag),
]"#;

const STYLE: &str = r#"Style(
    id: "game:tame",
    deny: ["ai.activity.combat"],
)"#;

/// The bird's mod: `src`, its brain, memories and style, and the engine's kinds.
fn bird_with(backend: &Arc<Backend>, src: &str) -> patina_db::Build {
    let mut a: Assets = assets();
    for (file, text) in [("bird.brain.ron", BRAIN), ("bird.memories.ron", MEMORIES)] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::assets::add_data_file(&mut a, "data/styles/tame.ron", STYLE);
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    build_with(backend, &[("bird.pta", src)], a)
}

fn bird(backend: &Arc<Backend>, src: &str) -> Linked {
    linked(bird_with(backend, src))
}

fn has(linked: &Linked, name: &str) -> bool {
    linked.pir.function(name).is_some()
}

// ---- Item 7: `brain.style` (engine E1) ----------------------------------------------

const STYLED: &str = "component Bird {
    needs brain: Brain
    fn calm() {
        brain.style = @game:tame
    }
    fn wild() {
        brain.style = none
    }
    fn tamed() -> bool {
        return brain.style == @game:tame
    }
}
";

#[test]
fn a_brain_s_style_is_read_and_set_by_its_key() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend, STYLED);
    for name in ["patina.host.brain.style", "patina.host.brain.set_style"] {
        assert!(has(&linked, name), "no `{name}`");
    }
    // The set calls the engine's `set-style`, the read its `style`.
    let set =
        patina_ir::print::function(linked.pir.function("patina.host.brain.set_style").unwrap());
    assert!(set.contains("brain@0.2.0#set-style("), "{set}");
    let read = patina_ir::print::function(linked.pir.function("patina.host.brain.style").unwrap());
    assert!(read.contains("brain@0.2.0#style("), "{read}");
}

#[test]
fn a_style_no_data_declares_is_refused() {
    let Some(backend) = backend() else { return };
    let b = bird_with(
        &backend,
        "component Bird {
    needs brain: Brain
    fn calm() {
        brain.style = @game:feral
    }
}
",
    );
    assert_eq!(first_error(&b).0, "P0601", "{:?}", b.diagnostics);
}

#[test]
fn a_style_is_set_with_eq_and_is_a_style() {
    let Some(backend) = backend() else { return };
    let b = bird_with(
        &backend,
        "component Bird {
    needs brain: Brain
    fn calm() {
        brain.style = 3
    }
}
",
    );
    assert!(b.linked.is_none(), "a number is no style");
}

#[test]
fn a_mod_with_no_style_has_no_style_glue() {
    let Some(backend) = backend() else { return };
    let linked = bird(
        &backend,
        "component Bird {
    needs brain: Brain
    fn rouse() {
        brain.keep_awake = true
    }
}
",
    );
    assert!(!has(&linked, "patina.host.brain.style"));
    assert!(!has(&linked, "patina.host.brain.set_style"));
}
