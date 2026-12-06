//! A library's `pub` trait in its `pub data` is a value no struct of its own need
//! offer (R9-1; the owner's decision, 2026-12-05) [Q2, K5]: the library
//! (`patina-r10-lang-tools`) declares the trait, a kind of data whose field holds it,
//! and a foreman that calls each job's tool; no struct of its offers the trait. Its
//! dependent (`patina-r10-lang-spade`) offers it with its own `Spade` and writes a
//! job of one. The engine loads the dependent's job at boot, which it refused while
//! the library's schema wrote the field as a string, and the library's code decodes
//! it and calls the spade's function through the engine.
//!
//! - `a_dependents_struct_in_a_librarys_pub_trait_field_boots_and_is_called_by_the_library`

mod proofs_r7_b_rig;
mod support;

use proofs_r7_b_rig::{Mod, archetype, rig};

const TOOLS: &str = "patina-r10-lang-tools";
const SPADE: &str = "patina-r10-lang-spade";

/// The library: no struct of its offers `Tool`.
const TOOLS_SCRIPT: &str = "pub trait Tool {
    fn work(depth: int) -> int
}

pub data Job in \"jobs/\"

pub struct Job {
    id: string
    tool: Tool
    more: [Tool] = []
}

component Foreman {
    sync var asked = 0
    sync var dug = 0

    on use(by: Player) {
        asked += 1
        for j in data.all(Job) {
            dug += j.tool.work(depth: 2)
            for t in j.more {
                dug += t.work(depth: 1)
            }
        }
    }
}
";

/// The dependent: its own struct offering the library's trait.
const SPADE_SCRIPT: &str = "pub struct Spade: Tool {
    strength: int = 1

    fn work(depth: int) -> int => strength * depth
}
";

const JOB: &str = "Job(id: \"patina-r10-lang-spade:dig\", tool: Spade(strength: 3), more: [Spade(), Spade(strength: 5)])\n";

/// [R9-1, Q2, K5] The dependent's job boots, its spades in the library's `Tool`
/// fields, and the library's foreman calls each through the engine: 3 × 2, then 1 × 1
/// and 5 × 1. Nothing went wrong at boot or in the run.
#[test]
fn a_dependents_struct_in_a_librarys_pub_trait_field_boots_and_is_called_by_the_library() {
    let mods = [
        Mod {
            id: TOOLS,
            deps: &[],
            toml: "",
            script: TOOLS_SCRIPT,
            files: &[],
        },
        Mod {
            id: SPADE,
            deps: &[TOOLS],
            toml: "",
            script: SPADE_SCRIPT,
            files: &[("data/jobs/dig.ron", JOB)],
        },
    ];
    let mut r = rig(
        &mods,
        &[],
        &[archetype(
            "yard",
            &[
                "patina-r10-lang-tools:foreman",
                "patina-r10-lang-tools:foreman--public",
            ],
        )],
    );
    // The library's schema holds the trait, as the engine read it.
    let written = std::fs::read_to_string(r.dirs[0].join("data/declarations/data_kinds.ron"))
        .expect("the library's schema");
    assert!(
        written.contains("(name: \"tool\", ty: Trait(\"Tool\"))"),
        "{written}"
    );
    let yard = r.spawn("yard", 1.0);
    r.ticks(2);
    let key = format!("{TOOLS}:foreman--public");
    r.use_on(yard);
    let problems = r.problems();
    assert_eq!(
        r.ints(yard, &key),
        [1, 12],
        "the spade's work through the library's field: {problems:#?}"
    );
    assert!(problems.is_empty(), "{problems:#?}");
    r.server.shutdown().unwrap();
}
