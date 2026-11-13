//! What a linked module holds (review findings BK1, BK2, BK12 and the depth of the
//! backend's passes). Skipped when no engine is linked.

mod review_backend_support;

use std::collections::BTreeMap;

use review_backend_support::*;

fn mod_files(name: &str) -> Vec<(String, String)> {
    let dir = root().join("tests/mods").join(name).join("scripts");
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "pta"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// BK1: the glue pushed the same helper twice (a mod with a world system and an
/// entity system got every skip function twice), and `assemble` let the second of
/// a name win. Every function of a linked module has its own name.
#[test]
fn bk1_a_linked_module_names_each_function_once() {
    let Some(backend) = backend() else { return };
    // King of the hill has a world system, an entity system and a task system.
    let files = mod_files("patina-koth");
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let linked = linked(build(&backend, &files));
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &linked.pir.functions {
        *seen.entry(f.name.as_str()).or_default() += 1;
    }
    let twice: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).collect();
    assert!(twice.is_empty(), "defined more than once: {twice:?}");
    assert!(seen.keys().any(|n| n.starts_with("patina.pc.skip.")));
}

/// BK1, the review's repro: a function named like an event its component handles
/// used to replace the handler silently. The checker refuses it (P0416, pt-sema),
/// so nothing is linked.
#[test]
fn bk1_a_function_named_like_a_handled_event_links_nothing() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "x.pta",
            "component X {
    sync var n = 0
    on use(other) { n += 1 }
    fn use(who: Entity) { n += 100 }
}
",
        )],
    );
    assert_eq!(first_error(&b).0, "P0416");
    assert!(b.linked.is_none());
}
