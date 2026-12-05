//! Shared and parent brains, checked per creature [H2]: a brain's `parent` is merged
//! in as the engine merges it (`manifold-ai`'s inheritance step: a child's activity
//! patches its parent's field by field, `"-key"` removes one, memories merge by key),
//! an `abstract` brain runs only through the brains that extend it, and each name a
//! brain file writes is resolved against every archetype that runs the brain,
//! directly or through a child brain: a name some archetype running it lacks is an
//! error naming that archetype (P0628). Without an engine it fails
//! (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_sema::{Assets, Diagnostic, Severity};

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::{backend, root};

/// Two birds' components: the crow rests and settles, the owl hoots.
const SCRIPTS: &str = "component Crow {
    needs brain: Brain

    fn tiredness() -> float { return 0.5 }
    fn settle() -> Outcome { return .done }
}

component Owl {
    needs brain: Brain

    fn hoot() -> float {
        if let seen = brain.recall(@game:seen) { return 1.0 }
        return 0.2
    }
}
";

/// The birds' shared brain, abstract: it rests, scored by `tiredness`, in a tree that
/// settles.
const BIRD: &str = r#"Brain(
    id: "game:bird",
    abstract: true,
    memories: ["game:seen"],
    kind: Some(Full(activities: [
        (id: "game:rest", tree: "game:rest_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("tiredness"), max: 1.0)]),
    ])),
)
StateTree(id: "game:rest_tree", root: State(name: "rest", tasks: [Script("settle")]))
"#;

const CROW: &str = r#"Brain(
    id: "game:crow",
    parent: "game:bird",
)
"#;

/// The owl rests as a bird does, scored by its own `hoot`.
const OWL: &str = r#"Brain(
    id: "game:owl",
    parent: "game:bird",
    kind: Some(Full(activities: [
        (id: "game:rest", considerations: [(input: Script("hoot"), max: 1.0)]),
    ])),
)
"#;

const MEMORIES: &str = r#"[MemoryKind(id: "game:seen", value: Entity)]"#;

/// An archetype `id` running brain `brain` and carrying `carries`.
fn archetype(id: &str, brain: &str, carries: &[&str]) -> String {
    let parts: String = carries.iter().map(|c| format!(" \"{c}\": (),")).collect();
    format!(
        "Archetype(id: \"{id}\", persistence: Saved, components: {{ \"manifold-sim:position\": (), \"manifold-ai:brain\": (def: \"{brain}\"),{parts} }})\n"
    )
}

/// The errors of mod `game` with `SCRIPTS`, brain files `brains` (name, text) and
/// data files `data` (path in the mod, text), as `file:line code message`.
fn errors(brains: &[(&str, &str)], data: &[(&str, String)]) -> Vec<String> {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut assets = Assets::parse(
        &std::fs::read_to_string(root().join("examples/assets.txt")).expect("the catalog"),
    );
    for (file, text) in brains {
        assets.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    for (path, text) in data {
        patina_manifold::assets::add_data_file(&mut assets, path, text);
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut assets);
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets);
    db.set_file("scripts/birds.pta", SCRIPTS.to_string());
    let d: Vec<Diagnostic> = db.build("game", &Default::default()).diagnostics;
    d.iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| {
            let text = brains
                .iter()
                .find(|(n, _)| d.file.ends_with(n))
                .map_or(SCRIPTS, |(_, t)| *t);
            let line = patina_syntax::LineIndex::new(text)
                .line_col(d.range.start)
                .line;
            format!("{}:{line} {} {}", d.file, d.code, d.message)
        })
        .collect()
}

fn birds(owl: &str) -> Vec<(&'static str, String)> {
    vec![
        ("bird.brain.ron", BIRD.to_string()),
        ("crow.brain.ron", CROW.to_string()),
        ("owl.brain.ron", owl.to_string()),
        ("birds.memories.ron", MEMORIES.to_string()),
    ]
}

fn brains<'a>(b: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    b.iter().map(|(n, t)| (*n, t.as_str())).collect()
}

/// A crow and an owl, each carrying its own component.
fn both() -> Vec<(&'static str, String)> {
    vec![
        (
            "data/archetypes/crow.ron",
            archetype("game:crow", "game:crow", &["game:crow"]),
        ),
        (
            "data/archetypes/owl.ron",
            archetype("game:owl", "game:owl", &["game:owl"]),
        ),
    ]
}

#[test]
fn a_parents_names_are_checked_against_each_creature_that_runs_it() {
    // The owl's rest keeps the bird's tree, which settles with the crow's `settle`:
    // the owl doesn't carry `Crow`. Its consideration is its own `hoot`, so the
    // bird's `tiredness` is the crow's alone.
    let b = birds(OWL);
    assert_eq!(
        errors(&brains(&b), &both()),
        [
            "bird.brain.ron:10 P0628 `game:owl` runs `game:owl`, whose activity runs this state tree, and doesn't carry `Crow`, which `settle` is on"
        ]
    );
    // An owl that rests as a bird does names `tiredness` through its parent.
    let plain = OWL.replace(
        "    kind: Some(Full(activities: [\n        (id: \"game:rest\", considerations: [(input: Script(\"hoot\"), max: 1.0)]),\n    ])),\n",
        "",
    );
    assert_ne!(plain, OWL);
    let b = birds(&plain);
    assert_eq!(
        errors(&brains(&b), &both()),
        [
            "bird.brain.ron:7 P0628 `game:owl` runs `game:owl`, which extends this brain, and doesn't carry `Crow`, which `tiredness` is on",
            "bird.brain.ron:10 P0628 `game:owl` runs `game:owl`, whose activity runs this state tree, and doesn't carry `Crow`, which `settle` is on",
        ]
    );
}

#[test]
fn a_creature_carrying_what_its_brain_names_checks() {
    // The owl carries `Crow` too: every name is on it.
    let data = vec![
        (
            "data/archetypes/crow.ron",
            archetype("game:crow", "game:crow", &["game:crow"]),
        ),
        (
            "data/archetypes/owl.ron",
            archetype("game:owl", "game:owl", &["game:owl", "game:crow"]),
        ),
    ];
    let b = birds(OWL);
    assert_eq!(errors(&brains(&b), &data), Vec::<String>::new());
    // With no archetype at all, each name is checked against the mod's components,
    // as before.
    assert_eq!(errors(&brains(&b), &[]), Vec::<String>::new());
}

#[test]
fn a_creatures_own_brain_names_what_it_lacks() {
    // The crow forgot its component: its brain's every name (the bird's, inherited)
    // is one it doesn't carry.
    let data = vec![
        (
            "data/archetypes/crow.ron",
            archetype("game:crow", "game:crow", &[]),
        ),
        (
            "data/archetypes/owl.ron",
            archetype("game:owl", "game:owl", &["game:owl", "game:crow"]),
        ),
    ];
    let b = birds(OWL);
    assert_eq!(
        errors(&brains(&b), &data),
        [
            "bird.brain.ron:7 P0628 `game:crow` runs `game:crow`, which extends this brain, and doesn't carry `Crow`, which `tiredness` is on",
            "bird.brain.ron:10 P0628 `game:crow` runs `game:crow`, whose activity runs this state tree, and doesn't carry `Crow`, which `settle` is on",
        ]
    );
}

#[test]
fn an_activity_a_child_removes_is_not_its_creatures() {
    // The owl drops the bird's rest: it runs neither the rest's tree nor its
    // consideration.
    let owl = r#"Brain(
    id: "game:owl",
    parent: "game:bird",
    kind: Some(Full(activities: [
        "-game:rest",
        (id: "game:hunt", tree: "game:hunt_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("hoot"), max: 1.0)]),
    ])),
)
StateTree(id: "game:hunt_tree", root: State(name: "hunt", tasks: []))
"#;
    let b = birds(owl);
    assert_eq!(errors(&brains(&b), &both()), Vec::<String>::new());
}

#[test]
fn a_patch_of_an_archetype_changes_the_brain_it_runs() {
    // A patch makes the crow an owl: it runs the owl's brain, whose `hoot` it lacks.
    let mut data = both();
    data.push((
        "data/archetypes/crow_as_owl.update.ron",
        "(target: \"game:crow\", components: { \"manifold-ai:brain\": (def: \"game:owl\") })\n"
            .to_string(),
    ));
    let b = birds(OWL);
    let got = errors(&brains(&b), &data);
    assert!(
        got.contains(
            &"owl.brain.ron:5 P0628 `game:crow` runs this brain and doesn't carry `Owl`, which `hoot` is on".to_string()
        ),
        "{got:#?}"
    );
    // It no longer runs the crow's brain through which only the bird's names reach
    // it: `settle` is the owl's tree's too, and the crow carries `Crow`.
    assert!(
        !got.iter()
            .any(|e| e.contains("`game:crow` runs `game:crow`")),
        "{got:#?}"
    );
}

#[test]
fn a_child_remembers_what_its_parent_lists() {
    // `hoot` recalls `game:seen`, which only the bird's brain lists: the owl's brain
    // has it through its parent. (With no parent, it is P0487.)
    let b = birds(OWL);
    assert!(errors(&brains(&b), &[]).is_empty());
    let orphan = OWL.replace("    parent: \"game:bird\",\n", "");
    let b = birds(&orphan);
    let got = errors(&brains(&b), &[]);
    assert!(got.iter().any(|e| e.contains("P0487")), "{got:#?}");
}

#[test]
fn a_brain_file_reads_its_parent_and_whether_it_is_abstract() {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let bird = patina_manifold::brain_defs::read("bird.brain.ron", BIRD, &backend.slots);
    let b = &bird.brains[0];
    assert!(b.is_abstract);
    assert_eq!(b.parent, None);
    assert_eq!(b.kind.as_deref(), Some("Full"));
    assert_eq!(b.kind_fields, ["activities"]);
    let s = &b.slots[0];
    assert_eq!(
        (
            s.field.as_str(),
            s.kind_field.as_deref(),
            s.activity.as_deref(),
            s.activity_field.as_deref()
        ),
        (
            "kind",
            Some("activities"),
            Some("game:rest"),
            Some("considerations")
        )
    );
    let owl = patina_manifold::brain_defs::read("owl.brain.ron", OWL, &backend.slots);
    let o = &owl.brains[0];
    assert!(!o.is_abstract);
    assert_eq!(
        o.parent.as_ref().map(|(p, _)| p.as_str()),
        Some("game:bird")
    );
    assert_eq!(o.fields, ["id", "parent", "kind"]);
    assert_eq!(o.activities[0].fields, ["id", "considerations"]);
}
