//! Rung 12, stages 2 and 3: a creature's hooks against Manifold's real host bundle
//! [H1 to H7]. A brain file names script code with `Script("name")`; the checker
//! reads the mod's brain files and checks both ways: each name against the mod's
//! components, each function against the shape of the place that names it.
//! Without an engine it fails (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic, Severity};
use patina_syntax::TextRange;

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::{backend, root};

/// The example's folder.
const FOLDER: &str = "examples/scripts/07-creature-hook";

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// A database of mod `game` holding `scripts` (name in `scripts/`, text) and the
/// brain files `data` (name, text), against the example corpus's catalog.
fn db(backend: &Arc<Backend>, scripts: &[(&str, &str)], data: &[(&str, &str)]) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    let mut assets = Assets::parse(&read("examples/assets.txt"));
    for (file, text) in data {
        assets.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut assets);
    db.set_assets(assets);
    for (name, text) in scripts {
        db.set_file(&format!("scripts/{name}"), text.to_string());
    }
    db
}

fn diagnostics(scripts: &[(&str, &str)], data: &[(&str, &str)]) -> Vec<Diagnostic> {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = db(&backend, scripts, data);
    db.build("game", &Default::default()).diagnostics
}

/// The example's brain and memory files, as the ladder hands them over.
fn example_data() -> Vec<(String, String)> {
    ["magpie.brain.ron", "magpie.memories.ron"]
        .iter()
        .map(|n| (n.to_string(), read(&format!("{FOLDER}/{n}"))))
        .collect()
}

fn borrowed(v: &[(String, String)]) -> Vec<(&str, &str)> {
    v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}

/// Every error, as `file:line:col code message`, in order.
fn errors(d: &[Diagnostic], texts: &[(&str, &str)]) -> Vec<String> {
    d.iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| {
            let text = texts
                .iter()
                .find(|(n, _)| d.file.ends_with(n))
                .map_or("", |(_, t)| *t);
            let at = patina_syntax::LineIndex::new(text).line_col(d.range.start);
            format!("{}:{}:{} {} {}", d.file, at.line, at.col, d.code, d.message)
        })
        .collect()
}

/// Every error of the example (or of a mistake standing in for its script).
fn example_errors(script: &str) -> Vec<String> {
    let data = example_data();
    let data = borrowed(&data);
    let d = diagnostics(&[("magpie.pta", script)], &data);
    let mut texts = vec![("magpie.pta", script)];
    texts.extend(data.iter().copied());
    errors(&d, &texts)
}

/// The text a diagnostic points at in `src`.
fn at<'s>(src: &'s str, d: &Diagnostic) -> &'s str {
    &src[d.range.start as usize..d.range.end as usize]
}

// ---- A small creature: a bird, its brain and memories ----------------------------

/// A bird's brain: `take` scores the drops its `Items` sense notices with `score`,
/// and runs `take_tree`, which flies to `target` and runs `task`; `idle` has no
/// targets and is scored by `idle`.
fn bird_brain(score: &str, idle: &str, target: &str, task: &str) -> String {
    format!(
        r#"Brain(
    id: "m:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "m:seen", filter: Unreserved)],
    memories: ["m:seen", "m:pal", "m:spot", "m:count", "m:when", "m:mood"],
    kind: Some(Full(activities: [
        (id: "m:take", tree: "m:take_tree", rank: Fixed(2), targets: Memory("m:seen"),
         considerations: [(input: Script("{score}"), max: 1.0)]),
        (id: "m:idle", tree: "m:idle_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("{idle}"), max: 1.0)]),
    ])),
)
StateTree(id: "m:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Script("{target}"), stop_within: 1.0), Script("{task}")]))
"#
    )
}

const BIRD_MEMORIES: &str = r#"[
    MemoryKind(id: "m:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "m:pal", value: Entity, persist: true),
    MemoryKind(id: "m:spot", value: Position),
    MemoryKind(id: "m:count", value: Int),
    MemoryKind(id: "m:when", value: Tick),
    MemoryKind(id: "m:mood", value: Tag),
    MemoryKind(id: "m:stray", value: Entity),
]"#;

/// A bird whose members are `body`, beside a brain whose places name `names`
/// (score, idle, target, task).
fn bird(body: &str, names: [&str; 4]) -> (String, String, Vec<Diagnostic>) {
    let src = format!("component Bird {{\n    needs brain: Brain\n{body}\n}}\n");
    let brain = bird_brain(names[0], names[1], names[2], names[3]);
    let d = diagnostics(
        &[("bird.pta", &src)],
        &[
            ("bird.brain.ron", &brain),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    );
    (src, brain, d)
}

/// The members of a bird whose hooks all fit.
const FITTING: &str = "
    let home: Marker
    fn score(drop: ItemDrop) -> float { return 0.5 }
    fn idle() -> float { return 0.1 }
    fn go(drop: Entity) -> Outcome { return .done }";

const NAMES: [&str; 4] = ["score", "idle", "home", "go"];

/// The errors, as `(code, message)`, in order.
fn coded(d: &[Diagnostic]) -> Vec<(&'static str, String)> {
    d.iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn a_bird_whose_hooks_fit_checks() {
    let (_, _, d) = bird(FITTING, NAMES);
    assert!(coded(&d).is_empty(), "{:#?}", coded(&d));
}

#[test]
fn g3_is_said_word_for_word() {
    // The ladder hands `g3.ron` over in place of the brain file it stands in for.
    let script = read(&format!("{FOLDER}/magpie.pta"));
    let g3 = read(&format!("{FOLDER}/mistakes/g3.ron"));
    let memories = read(&format!("{FOLDER}/magpie.memories.ron"));
    let d = diagnostics(
        &[("magpie.pta", &script)],
        &[("g3.ron", &g3), ("magpie.memories.ron", &memories)],
    );
    let first = d
        .iter()
        .find(|d| d.is_error() && d.file == "g3.ron")
        .expect("an error in g3.ron");
    let line = patina_syntax::LineIndex::new(&g3)
        .line_col(first.range.start)
        .line;
    assert_eq!(line, 17);
    assert_eq!(at(&g3, first), "shinyness");
    assert_eq!(first.message, "magpie.pta has no `shinyness`.");
    assert_eq!(
        first.help.as_deref(),
        Some(
            "Did you mean `shininess`? Brain files are checked against the scripts they name, both ways."
        )
    );
    let fix = &first.fixes[0];
    assert_eq!(fix.title, "Use shininess");
    // The fix edits the brain file, where the error is.
    assert_eq!(fix.edits[0].insert, "shininess");
    assert_eq!(fix.edits[0].range, first.range);
    // The fixed file names a function the script has.
    let mut fixed = g3.clone();
    fixed.replace_range(
        first.range.start as usize..first.range.end as usize,
        &fix.edits[0].insert,
    );
    let d = diagnostics(
        &[("magpie.pta", &script)],
        &[("g3.ron", &fixed), ("magpie.memories.ron", &memories)],
    );
    assert!(!d.iter().any(|d| d.is_error() && d.file == "g3.ron"));
}

#[test]
fn a_name_no_script_has_is_the_brain_files_error() {
    let (_, brain, d) = bird(FITTING, ["zzzz", "idle", "home", "go"]);
    let e = d.iter().find(|d| d.is_error()).expect("an error");
    assert_eq!(e.file, "bird.brain.ron");
    assert_eq!(at(&brain, e), "zzzz");
    assert_eq!(e.message, "no script of this mod has `zzzz`.");
    assert_eq!(
        e.help.as_deref(),
        Some("Brain files are checked against the scripts they name, both ways.")
    );
    // Deleting a used function is the same error, in a plain build.
    let (_, _, d) = bird(&FITTING.replace("fn idle()", "fn idel()"), NAMES);
    assert_eq!(
        coded(&d),
        [("P0480", "bird.pta has no `idle`.".to_string())]
    );
    assert_eq!(
        d[0].help.as_deref(),
        Some(
            "Did you mean `idel`? Brain files are checked against the scripts they name, both ways."
        )
    );
}

#[test]
fn removing_a_named_function_while_watching_is_the_scripts_error_too() {
    // `patina watch` and the studio hold the last build: an edit that takes a
    // function a brain names away is an error at its component as well.
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let brain = bird_brain("score", "idle", "home", "go");
    let data = [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", BIRD_MEMORIES),
    ];
    let src = format!("component Bird {{\n    needs brain: Brain\n{FITTING}\n}}\n");
    let mut db = db(&backend, &[("bird.pta", &src)], &data);
    assert!(coded(&db.build("game", &Default::default()).diagnostics).is_empty());
    let renamed = src.replace("fn idle()", "fn rest()");
    db.set_file("scripts/bird.pta", renamed.clone());
    let d = db.build("game", &Default::default()).diagnostics;
    let mine: Vec<&Diagnostic> = d.iter().filter(|d| d.file == "scripts/bird.pta").collect();
    assert_eq!(mine.len(), 1, "{:#?}", coded(&d));
    assert_eq!(mine[0].code, "P0490");
    assert_eq!(at(&renamed, mine[0]), "Bird");
    assert_eq!(
        mine[0].message,
        "`idle` is named by bird.brain.ron (line 9): removing it leaves that consideration with no score"
    );
    // The brain file's own error stands beside it.
    assert!(
        d.iter()
            .any(|d| d.code == "P0480" && d.file == "bird.brain.ron")
    );
    // Put back, both go.
    db.set_file("scripts/bird.pta", src);
    assert!(coded(&db.build("game", &Default::default()).diagnostics).is_empty());
}

#[test]
fn a_name_two_components_have_is_written_with_its_component() {
    let src = format!(
        "component Bird {{\n    needs brain: Brain\n{FITTING}\n}}\n\ncomponent Crow {{\n    fn idle() -> float {{ return 0.2 }}\n}}\n"
    );
    let brain = bird_brain("score", "idle", "home", "go");
    let data = [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", BIRD_MEMORIES),
    ];
    let d = diagnostics(&[("bird.pta", &src)], &data);
    assert_eq!(
        coded(&d),
        [(
            "P0481",
            "`idle` is on both `Bird` and `Crow`: write `Script(\"Bird.idle\")`".to_string()
        )]
    );
    assert_eq!(d[0].fixes[0].edits[0].insert, "Bird.idle");
    // `Component.name` is always accepted.
    let brain = bird_brain("score", "Crow.idle", "home", "Bird.go");
    let data = [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", BIRD_MEMORIES),
    ];
    let d = diagnostics(&[("bird.pta", &src)], &data);
    assert!(coded(&d).is_empty(), "{:#?}", coded(&d));
    // And says what it lacks.
    let brain = bird_brain("score", "Crow.idel", "home", "Jay.go");
    let data = [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", BIRD_MEMORIES),
    ];
    let d = diagnostics(&[("bird.pta", &src)], &data);
    assert_eq!(
        coded(&d),
        [
            ("P0480", "`Crow` has no `idel`".to_string()),
            ("P0480", "this mod has no component `Jay`".to_string()),
        ]
    );
}

#[test]
fn another_mods_function_needs_the_dependency() {
    let (_, _, d) = bird(FITTING, ["score", "base-logic:idle", "home", "go"]);
    assert_eq!(
        coded(&d),
        [(
            "P0483",
            "this mod doesn't depend on `base-logic`".to_string()
        )]
    );
}

/// A world component beside the bird, whose functions a brain names with `world.`.
const SEASONS: &str = "component Seasons {
    sync var day = 0
    let grazing = 0.5
    fn mild() -> float {
        if day < 180 { return 1.0 }
        return 0.25
    }
    fn ripe(drop: Entity) -> float { return 0.5 }
    fn now() -> Outcome { return .done }
    fn busy() -> float {
        day += 1
        return 1.0
    }
}
";

/// The bird and the world's seasons, beside a brain whose places name `names`.
fn bird_and_seasons(names: [&str; 4]) -> Vec<Diagnostic> {
    let src = format!(
        "component Bird {{
    needs brain: Brain
{FITTING}
}}
"
    );
    let brain = bird_brain(names[0], names[1], names[2], names[3]);
    diagnostics(
        &[("bird.pta", &src), ("seasons.pta", SEASONS)],
        &[
            ("bird.brain.ron", &brain),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    )
}

#[test]
fn a_world_components_function_is_a_hook() {
    // A score with nothing to score, and one given the drop its activity is about:
    // each a world component's function, computing only [H2].
    let d = bird_and_seasons(["world.Seasons.ripe", "world.Seasons.mild", "home", "go"]);
    assert!(coded(&d).is_empty(), "{:#?}", coded(&d));
}

#[test]
fn a_world_hook_is_checked_both_ways() {
    let d = bird_and_seasons(["score", "world.Seasons.mlid", "home", "go"]);
    assert_eq!(
        coded(&d),
        [("P0480", "`Seasons` has no function `mlid`".to_string())]
    );
    let d = bird_and_seasons(["score", "world.Season.mild", "home", "go"]);
    assert_eq!(
        coded(&d),
        [("P0480", "this mod has no component `Season`".to_string())]
    );
    let first = d.iter().find(|d| d.is_error()).unwrap();
    assert_eq!(first.fixes[0].edits[0].insert, "world.Seasons.mild");
    // Its shape, as any hook's: a score is a number.
    let d = bird_and_seasons(["score", "world.Seasons.now", "home", "go"]);
    assert_eq!(coded(&d)[0].0, "P0482", "{:?}", coded(&d));
    // A score changes nothing, the world's included [H3].
    let d = bird_and_seasons(["score", "world.Seasons.busy", "home", "go"]);
    assert_eq!(coded(&d)[0].0, "P0491", "{:?}", coded(&d));
}

#[test]
fn a_world_task_and_a_world_setting_are_not_built() {
    let d = bird_and_seasons(["score", "idle", "home", "world.Seasons.now"]);
    assert_eq!(
        coded(&d),
        [(
            "P0484",
            "a world component's task (`world.Seasons.now`) isn't built in this compiler yet"
                .to_string()
        )]
    );
    let d = bird_and_seasons(["score", "idle", "world.Seasons.grazing", "go"]);
    assert_eq!(
        coded(&d),
        [(
            "P0484",
            "a world component's setting or `var` (`world.Seasons.grazing`) isn't built as a hook in this compiler yet"
                .to_string()
        )]
    );
}

#[test]
fn an_event_is_heard() {
    let src =
        format!("component Bird {{\n    needs brain: Brain\n{FITTING}\n    event called()\n}}\n");
    let brain = bird_brain("score", "idle", "home", "go").replace(
        "kind: Some(",
        "impulses: [(on: Event([Script(\"called\")]), activity: Some(\"m:idle\"), rank: 4)],\n    kind: Some(",
    );
    let data = [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", BIRD_MEMORIES),
    ];
    let d = diagnostics(&[("bird.pta", &src)], &data);
    assert!(coded(&d).is_empty(), "{:?}", coded(&d));
    // An event no component declares is the usual both-ways error, with the
    // closest event's name [H6; creatures-1].
    let brain = brain.replace("Script(\"called\")", "Script(\"caled\")");
    let data = [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", BIRD_MEMORIES),
    ];
    let d = diagnostics(&[("bird.pta", &src)], &data);
    assert_eq!(
        coded(&d),
        [(
            "P0480",
            "no script of this mod declares an event `caled`.".to_string()
        )]
    );
}

#[test]
fn each_place_takes_its_shape() {
    // A task where a consideration's input goes, and a score where a task goes.
    let (_, _, d) = bird(FITTING, ["go", "idle", "home", "idle"]);
    assert_eq!(
        coded(&d),
        [
            (
                "P0482",
                "`go` returns `Outcome`, so it is a task, but here it is a consideration's input: a consideration needs a number.".to_string()
            ),
            (
                "P0482",
                "`idle` returns `float`, so it is a consideration, but here it is a task: a task needs a function that returns `Outcome`.".to_string()
            ),
        ]
    );
    // A setting is a target, and nothing else.
    let (_, _, d) = bird(FITTING, ["score", "home", "home", "go"]);
    assert_eq!(
        coded(&d),
        [(
            "P0482",
            "`home` is a setting, but here it is a consideration's input: a consideration needs a number.".to_string()
        )]
    );
    // A target may be a function giving an entity or a place, or a var.
    let body = format!(
        "{FITTING}\n    var perch: Vec3? = none\n    fn near() -> Entity? {{ return none }}"
    );
    for target in ["perch", "near"] {
        let (_, _, d) = bird(&body, ["score", "idle", target, "go"]);
        assert!(coded(&d).is_empty(), "{target}: {:#?}", coded(&d));
    }
}

#[test]
fn a_hooks_signature_is_the_scripts_error() {
    // A score is a plain number.
    let body = FITTING.replace(
        "fn idle() -> float { return 0.1 }",
        "fn idle() -> distance { return 1m }",
    );
    let (src, _, d) = bird(&body, NAMES);
    assert_eq!(
        coded(&d),
        [(
            "P0485",
            "`idle` is a consideration (bird.brain.ron): a score is a plain number, and this is a distance".to_string()
        )]
    );
    assert_eq!(d[0].file, "scripts/bird.pta");
    assert_eq!(at(&src, &d[0]), "distance");
    // An activity with no targets gives its score nothing.
    let body = FITTING.replace("fn idle() -> float", "fn idle(e: Entity) -> float");
    let (src, _, d) = bird(&body, NAMES);
    assert_eq!(
        coded(&d),
        [(
            "P0486",
            "`idle` is a consideration (bird.brain.ron): its activity has no targets, so it takes nothing".to_string()
        )]
    );
    assert_eq!(at(&src, &d[0]), "e");
    // A drop the sense noticed is an `ItemDrop` or an `Entity`; one value at most.
    let body = FITTING.replace("fn score(drop: ItemDrop)", "fn score(drop: Player)");
    let (_, _, d) = bird(&body, NAMES);
    assert_eq!(
        coded(&d),
        [(
            "P0486",
            "`score` is a consideration (bird.brain.ron): it is given the drop its brain noticed, an `ItemDrop` or an `Entity`, and this is a Player".to_string()
        )]
    );
    let body = FITTING.replace("fn score(drop: ItemDrop)", "fn score(drop: Entity, n: int)");
    let (_, _, d) = bird(&body, NAMES);
    assert_eq!(
        coded(&d),
        [(
            "P0486",
            "`score` is a consideration (bird.brain.ron): the brain gives it one value at most, its target".to_string()
        )]
    );
}

// ---- Memories [H6] ---------------------------------------------------------------

/// A bird whose task `go` runs `line` first: a task may write memories, where a
/// score only computes [H3].
fn bird_doing(line: &str) -> Vec<(&'static str, String)> {
    let body = FITTING.replace(
        "fn go(drop: Entity) -> Outcome { return .done }",
        &format!("fn go(drop: Entity) -> Outcome {{\n        {line}\n        return .done\n    }}"),
    );
    coded(&bird(&body, NAMES).2)
}

#[test]
fn recall_and_remember_are_typed_by_the_kind() {
    for ok in [
        "if let pal = brain.recall(@m:pal) { if pal == entity { return .done } }",
        "if let p = brain.recall(@m:spot) { let q: Vec3 = p }",
        "let n: int? = brain.recall(@m:count)",
        "brain.remember(@m:pal, value: entity)",
        "brain.remember(@m:spot, value: entity.position, for: 5s)",
        "brain.forget(@m:count)",
        // A tick is how long ago, on the play clock [creatures-1].
        "let w: time? = brain.recall(@m:when)",
        "brain.remember(@m:when, value: 2s)",
    ] {
        assert_eq!(bird_doing(ok), [], "{ok}");
    }
    assert!(
        !bird_doing("brain.remember(@m:count, value: entity)").is_empty(),
        "an int kind takes an int"
    );
}

#[test]
fn a_memory_the_brain_doesnt_list_is_refused() {
    assert_eq!(
        bird_doing("brain.forget(@m:stray)"),
        [(
            "P0487",
            "the bird's brain (bird.brain.ron) doesn't remember `m:stray`: add it to its `memories`".to_string()
        )]
    );
    // A tag, by its key (engine E2, creatures-1b).
    assert_eq!(bird_doing("let w: Tag? = brain.recall(@m:mood)"), []);
    assert!(
        !bird_doing("brain.remember(@m:mood, value: 3)").is_empty(),
        "a tag kind takes a tag"
    );
}

// ---- Outcome, comparisons, events -------------------------------------------------

#[test]
fn failed_is_failed_other() {
    for body in [
        "fn go(drop: Entity) -> Outcome { return .failed }",
        "fn go(drop: Entity) -> Outcome { return .failed(.full) }",
        "fn go(drop: Entity) -> Outcome { return Outcome.failed }",
    ] {
        let body = FITTING.replace("fn go(drop: Entity) -> Outcome { return .done }", body);
        let (_, _, d) = bird(&body, NAMES);
        assert!(coded(&d).is_empty(), "{body}: {:#?}", coded(&d));
    }
}

/// The prelude's `Fail` is the engine's fail codes, each case's number its code
/// [H4]: the host's table (`exports.brain_hooks.fail_codes`, E10), put in the
/// prelude when the backend reads it. The compiler keeps no list of its own.
#[test]
fn fail_is_the_engines_fail_codes() {
    let engine = engine::engine().expect("an engine checkout");
    let Some(backend) = backend() else { return };
    let fail = backend.prelude.ty("Fail").expect("the prelude's `Fail`");
    let patina_sema::Ty::Enum(i) = fail else {
        panic!("`Fail` is a plain enum");
    };
    let ours = backend.prelude.enums[usize::from(i)].cases.clone();
    let host: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(engine.join("crates/manifold-wit/wit/host.json")).unwrap(),
    )
    .unwrap();
    let mut rows: Vec<(u64, String)> = host["exports"]["brain_hooks"]["fail_codes"]
        .as_array()
        .expect("E10's table")
        .iter()
        .map(|r| {
            (
                r["code"].as_u64().unwrap(),
                r["name"].as_str().unwrap().into(),
            )
        })
        .collect();
    rows.sort();
    assert!(
        rows.iter()
            .enumerate()
            .all(|(i, (code, _))| *code == i as u64),
        "the codes run from 0 with no gap: {rows:?}"
    );
    let theirs: Vec<String> = rows.into_iter().map(|(_, n)| n).collect();
    assert_eq!(ours, theirs);
    assert!(ours.iter().any(|c| c == "full") && ours.iter().any(|c| c == "other"));
}

#[test]
fn entities_and_items_compare() {
    for line in [
        "if brain.recall(@m:pal) == entity { return .done }",
        "if @base:diamond == @base:glass_bead { return .done }",
    ] {
        assert_eq!(bird_doing(line), [], "{line}");
    }
}

#[test]
fn a_components_event_carries_an_item_and_a_player() {
    let body =
        format!("{FITTING}\n    event hid(kind: Item)\n    event befriended(player: Player)");
    let (_, _, d) = bird(&body, NAMES);
    assert!(coded(&d).is_empty(), "{:#?}", coded(&d));
}

// ---- `on given` --------------------------------------------------------------------

/// A bird that hears gifts with `handler`, beside a nest.
fn bird_given(handler: &str) -> Vec<(&'static str, String)> {
    let body = format!("{FITTING}\n    let nest: Container\n    {handler}");
    coded(&bird(&body, NAMES).2)
}

#[test]
fn on_given_names_the_gift_and_the_giver() {
    for handler in [
        // The items are the run's to hand on; the giver may be any entity.
        "on given(stack: ItemStack, by: Entity) { nest.put_or_drop(stack) }",
        // A player only.
        "on given(stack: ItemStack, by: Player) { nest.put_or_drop(stack) }",
        // The names are the creator's, and a type may be left to the event.
        "on given(gift, from) { nest.put_or_drop(gift) }",
        // Naming no stack lifts nothing: the items stay in the creature's container.
        "on given { }",
        "on given() { }",
        "on given(stack: ItemStack) { nest.put_or_drop(stack) }",
    ] {
        assert_eq!(bird_given(handler), [], "{handler}");
    }
}

#[test]
fn on_given_refuses_what_it_does_not_give() {
    assert_eq!(
        bird_given("on given(stack: int, by: Player) { }"),
        [(
            "P0503",
            "`given`'s stack is an ItemStack, so it can't be an int".to_string()
        )]
    );
    assert_eq!(
        bird_given("on given(stack: ItemStack, by: Player, when: int) { nest.put_or_drop(stack) }"),
        [(
            "P0502",
            "`given` gives 2 value(s); there is nothing for `when`".to_string()
        )]
    );
}

#[test]
fn a_gift_named_must_be_handed_on() {
    // The items are the run's once named [A6]: left in no one's hands they would
    // vanish.
    assert_eq!(
        bird_given("on given(stack: ItemStack, by: Player) { }"),
        [(
            "P0706",
            "`stack` would vanish here: it's never given to anyone.".to_string()
        )]
    );
}

// ---- The example ------------------------------------------------------------------

#[test]
fn the_magpie_checks() {
    let src = read(&format!("{FOLDER}/magpie.pta"));
    assert_eq!(example_errors(&src), Vec::<String>::new());
}

// ---- Stage 3: what a hook may do [H3, H4] -----------------------------------------

const COMPUTES: &str = "`score` is a consideration (bird.brain.ron), so it can only work things out, not change anything.";
const OFTEN: &str = "often several times a second, and its answer must not depend on how often. Do this in a task instead.";

/// A bird whose `score` runs `line` first, beside `extra` members.
fn scoring(line: &str, extra: &str) -> (String, Vec<Diagnostic>) {
    let members = format!(
        "{extra}
    let home: Marker
    fn score(drop: ItemDrop) -> float {{
        {line}
        return 0.5
    }}
    fn idle() -> float {{ return 0.1 }}
    fn go(drop: Entity) -> Outcome {{ return .done }}"
    );
    let (src, _, d) = bird(&members, NAMES);
    (src, d)
}

/// The one error of `d`, and the text it points at in `src`.
fn the_error<'s>(src: &'s str, d: &[Diagnostic]) -> (&'s str, Diagnostic) {
    let errors: Vec<&Diagnostic> = d.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{:#?}", coded(d));
    (at(src, errors[0]), errors[0].clone())
}

fn line_of(src: &str, needle: &str) -> u32 {
    let at = src.find(needle).unwrap_or_else(|| panic!("no `{needle}`"));
    patina_syntax::LineIndex::new(src).line_col(at as u32).line
}

#[test]
fn a_score_changes_nothing() {
    // Each kind of change, at the change itself [H3].
    for (line, extra, token) in [
        ("seen += 1", "var seen = 0", "seen"),
        (
            "emit spotted(drop.kind)",
            "event spotted(kind: Item)",
            "emit spotted(drop.kind)",
        ),
        ("start fly()", "fn fly() { wait 1s }", "start fly()"),
        ("wait 1s", "", "wait 1s"),
        // A journaled host member, and a kept one: `read` mode admits neither.
        ("entity.play_sound(@base:door_creak)", "", "play_sound"),
        (
            "entity.play_cue(@base:door_creak, at: entity.position)",
            "",
            "play_cue",
        ),
        // The brain's own memory, written.
        ("brain.forget(@m:pal)", "", "forget"),
        // The creature pinned awake, a member that is set [H7; creatures-1].
        ("brain.keep_awake = true", "", "keep_awake"),
        // The carry: a stack let go of.
        ("beak.drop_here()", "needs beak: Carrier", "drop_here"),
    ] {
        let (src, d) = scoring(line, extra);
        let (text, e) = the_error(&src, &d);
        assert_eq!((e.code, text), ("P0491", token), "{line}");
        assert_eq!(e.message, COMPUTES, "{line}");
        assert_eq!(
            e.help.as_deref(),
            Some(format!("It runs for every drop the bird sees, {OFTEN}").as_str()),
            "{line}"
        );
        assert_eq!(e.fixes[0].title, "Remove the change", "{line}");
    }
}

#[test]
fn random_is_refused_for_its_own_reason() {
    let (src, d) = scoring("let n = random(in: 1..3)", "");
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0491", "random(in: 1..3)"));
    assert_eq!(e.message, COMPUTES);
    assert_eq!(
        e.help.as_deref(),
        Some(
            "`random` answers differently each time it is asked, so what the bird chooses would depend on when it asks. Do this in a task instead."
        )
    );
    // Not the whole statement: no fix takes the `let` away.
    assert!(e.fixes.is_empty());
}

#[test]
fn a_score_reads_what_it_likes() {
    // Settings, vars, lists, memories, the drop, other functions that only read,
    // and functions that call each other round.
    let (_, d) = scoring(
        "if liked.contains(drop.kind) && seen > 0 && brain.recall(@m:pal) == none && even(2) { return 1.0 }",
        "let liked: [Item] = [@base:diamond]
    var seen = 0
    fn even(n: int) -> bool {
        if n == 0 { return true }
        return odd(n - 1)
    }
    fn odd(n: int) -> bool {
        if n == 0 { return false }
        return even(n - 1)
    }",
    );
    assert_eq!(coded(&d), []);
}

#[test]
fn a_change_through_a_call_is_said_at_the_call() {
    let (src, d) = scoring("tidy()", "var seen = 0\n    fn tidy() { seen += 1 }");
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0491", "tidy"));
    assert_eq!(e.message, COMPUTES);
    let line = line_of(&src, "seen += 1");
    assert_eq!(
        e.help,
        Some(format!(
            "`tidy` changes `seen` (bird.pta line {line}). It runs for every drop the bird sees, {OFTEN}"
        ))
    );
    // Two calls down: the function that changes is named, and the way to it.
    let (src, d) = scoring(
        "let n = tally()",
        "var seen = 0
    fn tally() -> int { count(); return seen }
    fn count() { seen += 1 }",
    );
    let (text, e) = the_error(&src, &d);
    assert_eq!(text, "tally");
    let line = line_of(&src, "seen += 1");
    assert_eq!(
        e.help,
        Some(format!(
            "`tally` calls `count`, which changes `seen` (bird.pta line {line}). It runs for every drop the bird sees, {OFTEN}"
        ))
    );
    // The first change in source order wins.
    let (src, d) = scoring(
        "tidy()\n        seen += 1",
        "var seen = 0\n    fn tidy() { seen += 1 }",
    );
    assert_eq!(the_error(&src, &d).0, "tidy");
}

#[test]
fn removing_the_change_leaves_a_score_that_checks() {
    let (src, d) = scoring("seen += 1", "var seen = 0");
    let (_, e) = the_error(&src, &d);
    let fix = &e.fixes[0].edits[0];
    let mut fixed = src.clone();
    fixed.replace_range(
        fix.range.start as usize..fix.range.end as usize,
        &fix.insert,
    );
    assert!(!fixed.contains("seen += 1"), "{fixed}");
    let brain = bird_brain("score", "idle", "home", "go");
    let d = diagnostics(
        &[("bird.pta", &fixed)],
        &[
            ("bird.brain.ron", &brain),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    );
    assert_eq!(coded(&d), []);
}

#[test]
fn a_target_and_a_score_with_nothing_to_score_say_when_they_run() {
    let body = "var seen = 0
    fn score(drop: ItemDrop) -> float { return 0.5 }
    fn idle() -> float {
        seen += 1
        return 0.1
    }
    fn home(drop: Entity) -> Entity {
        seen += 2
        return drop
    }
    fn go(drop: Entity) -> Outcome { return .done }";
    let (src, _, d) = bird(body, NAMES);
    let errors: Vec<&Diagnostic> = d.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 2, "{:#?}", coded(&d));
    let idle = errors
        .iter()
        .find(|e| at(&src, e) == "seen" && e.message.contains("`idle`"));
    let idle = idle.expect("idle's error");
    assert_eq!(
        idle.message,
        "`idle` is a consideration (bird.brain.ron), so it can only work things out, not change anything."
    );
    assert_eq!(
        idle.help,
        Some(format!("It runs whenever the bird chooses, {OFTEN}"))
    );
    let home = errors
        .iter()
        .find(|e| e.message.contains("`home`"))
        .expect("home's error");
    assert_eq!(
        home.message,
        "`home` is a target (bird.brain.ron), so it can only work things out, not change anything."
    );
    assert_eq!(
        home.help,
        Some(format!(
            "It runs whenever the bird looks for its target, {OFTEN}"
        ))
    );
}

#[test]
fn g1_is_said_word_for_word() {
    let g1 = read(&format!("{FOLDER}/mistakes/g1.pta"));
    let data = example_data();
    let data = borrowed(&data);
    let d = diagnostics(&[("magpie.pta", &g1)], &data);
    let e = d.iter().find(|d| d.is_error()).expect("an error");
    assert_eq!(
        patina_syntax::LineIndex::new(&g1)
            .line_col(e.range.start)
            .line,
        18
    );
    assert_eq!(at(&g1, e), "drop_here");
    assert_eq!(
        e.message,
        "`shininess` is a consideration (magpie.brain.ron), so it can only work things out, not change anything."
    );
    assert_eq!(
        e.help.as_deref(),
        Some(
            "It runs for every drop the magpie sees, often several times a second, and its answer must not depend on how often. Do this in a task instead."
        )
    );
    let fix = &e.fixes[0];
    assert_eq!(fix.title, "Remove the change");
    let mut fixed = g1.clone();
    let edit = &fix.edits[0];
    fixed.replace_range(
        edit.range.start as usize..edit.range.end as usize,
        &edit.insert,
    );
    assert!(
        fixed.contains("if liked.contains(drop.kind) { return 0.6 }"),
        "{fixed}"
    );
    assert_eq!(example_errors(&fixed), Vec::<String>::new());
}

// ---- A task [H4] ------------------------------------------------------------------

/// A bird whose task `go` is `body`, beside `extra` members.
fn tasking(body: &str, extra: &str) -> (String, Vec<Diagnostic>) {
    let members = format!(
        "{extra}
    let home: Marker
    fn score(drop: ItemDrop) -> float {{ return 0.5 }}
    fn idle() -> float {{ return 0.1 }}
    fn go(drop: Entity) -> Outcome {{
        {body}
    }}"
    );
    let (src, _, d) = bird(&members, NAMES);
    (src, d)
}

#[test]
fn a_task_waits_for_a_time_or_a_call() {
    let (_, d) = tasking(
        "wait 1s\n        fly()\n        return .done",
        "fn fly() { wait 2s }",
    );
    assert_eq!(coded(&d), []);
    let (src, d) = tasking(
        "wait until ready\n        return .done",
        "var ready = false",
    );
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0492", "wait until ready"));
    assert_eq!(
        e.message,
        "`go` is a task (bird.brain.ron), and a task can't `wait until` in this compiler"
    );
    assert_eq!(
        e.help.as_deref(),
        Some(
            "A waiting task wakes only when its wait is over. Wait a while and look again: `while !ready { wait 0.25s }`."
        )
    );
    // Through a call: at the call.
    let (src, d) = tasking(
        "settle()\n        return .done",
        "var ready = false\n    fn settle() { wait until ready }",
    );
    let (text, e) = the_error(&src, &d);
    assert_eq!(text, "settle");
    let line = line_of(&src, "wait until ready");
    assert_eq!(
        e.help,
        Some(format!(
            "`settle` waits until something is true (bird.pta line {line}). A waiting task wakes only when its wait is over. Wait a while and look again: `while !ready {{ wait 0.25s }}`."
        ))
    );
}

#[test]
fn a_task_starts_no_task() {
    let (src, d) = tasking("start fly()\n        return .done", "fn fly() { wait 2s }");
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0492", "start fly()"));
    assert_eq!(
        e.message,
        "`go` is a task (bird.brain.ron), and a task belongs to the brain: it can't start one of its own"
    );
    assert_eq!(
        e.help.as_deref(),
        Some(
            "Call the function instead: the task waits for it, and the brain stops both together."
        )
    );
}

#[test]
fn every_way_out_of_a_task_says_how_it_went() {
    let (src, d) = tasking("if drop == entity { return }\n        return .done", "");
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0493", "return"));
    assert_eq!(e.message, "`go` is a task: every way out says how it went.");
    assert_eq!(
        e.help.as_deref(),
        Some(
            "Return `.done` or `.failed`, so the brain knows whether to carry on or choose again."
        )
    );
    let fix = &e.fixes[0];
    assert_eq!(fix.title, "Return .failed");
    assert_eq!(fix.edits[0].insert, " .failed");
    assert_eq!(fix.edits[0].range, TextRange::empty(e.range.end));
    // Reaching the end: at the closing brace.
    let (src, d) = tasking("if drop == entity { return .done }", "");
    let (_, e) = the_error(&src, &d);
    assert_eq!(e.code, "P0493");
    assert_eq!(
        &src[e.range.start as usize..e.range.start as usize + 1],
        "}"
    );
    // A function the brain doesn't name keeps the words every function has.
    let (_, d) = tasking(
        "return .done",
        "fn other() -> Outcome {\n        if true { return }\n        return .done\n    }",
    );
    assert_eq!(
        coded(&d),
        [(
            "P0319",
            "this function must give back an Outcome".to_string()
        )]
    );
}

#[test]
fn g2_is_said_word_for_word() {
    let g2 = read(&format!("{FOLDER}/mistakes/g2.pta"));
    let data = example_data();
    let data = borrowed(&data);
    let d = diagnostics(&[("magpie.pta", &g2)], &data);
    let e = d.iter().find(|d| d.is_error()).expect("an error");
    assert_eq!(
        patina_syntax::LineIndex::new(&g2)
            .line_col(e.range.start)
            .line,
        25
    );
    assert_eq!(at(&g2, e), "return");
    assert_eq!(
        e.message,
        "`hide_treasure` is a task: every way out says how it went."
    );
    assert_eq!(
        e.help.as_deref(),
        Some(
            "Return `.done` or `.failed`, so the brain knows whether to carry on or choose again."
        )
    );
    let fix = &e.fixes[0];
    assert_eq!(fix.title, "Return .failed");
    let mut fixed = g2.clone();
    let edit = &fix.edits[0];
    fixed.replace_range(
        edit.range.start as usize..edit.range.end as usize,
        &edit.insert,
    );
    assert!(fixed.contains("let loot = beak.held ?? return .failed\n"));
    assert_eq!(example_errors(&fixed), Vec::<String>::new());
}

// ---- A handled failure undoes its arguments' work [A2, open question 2] ----------

/// A bird whose task hands its beak's stack to a nest with `body`.
fn handing(body: &str) -> Vec<(&'static str, String)> {
    coded(&tasking(body, "needs beak: Carrier\n    let nest: Container").1)
}

#[test]
fn a_failed_put_gives_the_take_back() {
    // The take is the call's argument: a failed put undoes both, and nothing is
    // held on the way out.
    assert_eq!(
        handing("nest.put(beak.take()) ?? return .failed(.full)\n        return .done"),
        []
    );
    assert_eq!(
        handing(
            "match nest.put(beak.take()) {\n            .full => { return .failed(.full) }\n            else => { }\n        }\n        return .done"
        ),
        []
    );
    // A stack taken before the call is still held when it fails: leaving then
    // would lose it.
    for body in [
        "let stack = beak.take()\n        nest.put(stack) ?? return .failed(.full)\n        return .done",
        "let stack = beak.take()\n        match nest.put(stack) {\n            .full => { return .failed(.full) }\n            else => { }\n        }\n        return .done",
    ] {
        let e = handing(body);
        assert_eq!(e.len(), 1, "{body}: {e:#?}");
        assert_eq!(e[0].0, "P0706", "{body}");
        assert!(e[0].1.starts_with("`stack` would vanish here"), "{e:#?}");
    }
    // `if let` takes the success, and `else` the failure [A1]: the same rule.
    assert_eq!(
        handing(
            "if let done = nest.put(beak.take()) { } else { return .failed(.full) }\n        return .done"
        ),
        []
    );
    let e = handing(
        "let stack = beak.take()\n        if let done = nest.put(stack) { } else { return .failed(.full) }\n        return .done",
    );
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!(e[0].0, "P0706");
    assert!(e[0].1.starts_with("`stack` would vanish here"), "{e:#?}");
    // Handed on in `else`, where the failed put gave it back, it is fine.
    assert_eq!(
        handing(
            "let stack = beak.take()\n        if let done = nest.put(stack) { } else { nest.put_or_drop(stack) }\n        return .done"
        ),
        []
    );
}

/// `else` in a `match` over a call that can fail is what the arms before it leave:
/// with every failure named, it is the success, and what the call took is gone.
#[test]
fn else_after_every_failure_is_the_success() {
    assert_eq!(
        handing(
            "let stack = beak.take()\n        match nest.put(stack) {\n            .full => { nest.put_or_drop(stack) }\n            else => { }\n        }\n        return .done"
        ),
        []
    );
    // In it the stack is the put's: handing it on again is an error.
    let e = handing(
        "let stack = beak.take()\n        match nest.put(stack) {\n            .full => { nest.put_or_drop(stack) }\n            else => { nest.put_or_drop(stack) }\n        }\n        return .done",
    );
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!(
        e[0],
        (
            "P0721",
            "`stack` was handed over above, so it can't be used here.".to_string()
        )
    );
}

// ---- Another mod's function, against its surface [X4, H2] ------------------------

/// A dependency, `base-logic`: one `pub` component with `pub` functions of each
/// kind, a private one, and a component that isn't `pub`.
const HERD: &str = "pub component Herd {
    var alarm = 0
    pub fn flee_score(drop: ItemDrop) -> float {
        if alarm > 0 { return 1.0 }
        return 0.5
    }
    pub fn stir(drop: ItemDrop) -> float {
        alarm += 1
        return 0.2
    }
    pub fn graze(drop: Entity) -> Outcome {
        wait 1s
        return .done
    }
    pub fn calm() -> bool { return alarm == 0 }
    fn secret() -> float { return 0.1 }
}

component Quiet {
    pub fn hush() -> float { return 0.0 }
}
";

/// `base-logic`'s surface, as its own check gives it.
fn herd_surface(backend: &Arc<Backend>, text: &str) -> patina_sema::Interface {
    let mut dep = db(backend, &[("herd.pta", text)], &[]);
    dep.interface("base-logic")
}

/// A bird whose brain names `names` (score, idle, target, task), depending on
/// `base-logic`.
fn bird_depending(names: [&str; 4]) -> Vec<(&'static str, String)> {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let brain = bird_brain(names[0], names[1], names[2], names[3]);
    let src = format!("component Bird {{\n    needs brain: Brain\n{FITTING}\n}}\n");
    let mut db = db(
        &backend,
        &[("bird.pta", &src)],
        &[
            ("bird.brain.ron", &brain),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    );
    db.set_interfaces(vec![herd_surface(&backend, HERD)]);
    coded(&db.build("game", &Default::default()).diagnostics)
}

#[test]
fn a_surface_lists_its_pub_functions_and_which_compute_only() {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let surface = herd_surface(&backend, HERD);
    assert!(
        surface.text.contains(
            "pub component Herd {
    pub fn flee_score(drop: ItemDrop) -> float // computes only
    pub fn stir(drop: ItemDrop) -> float
    pub fn graze(drop: Entity) -> Outcome // waits
    pub fn calm() -> bool // computes only
}"
        ),
        "{}",
        surface.text
    );
    // Nothing private, nothing of a component that isn't `pub`, no bodies.
    for gone in ["secret", "Quiet", "hush", "alarm", "return"] {
        assert!(!surface.text.contains(gone), "{gone}: {}", surface.text);
    }
    // A body that starts changing something changes the surface, so its
    // dependents check again.
    let changed = herd_surface(
        &backend,
        &HERD.replace(
            "if alarm > 0 { return 1.0 }",
            "if alarm > 0 {\n            alarm = 0\n            return 1.0\n        }",
        ),
    );
    assert_ne!(changed.text, surface.text);
    assert!(
        changed
            .text
            .contains("    pub fn flee_score(drop: ItemDrop) -> float\n")
    );
    // An edit that changes nothing `pub` gives the same surface.
    let same = herd_surface(&backend, &HERD.replace("return 0.1", "return 0.3"));
    assert_eq!(same.text, surface.text);
}

#[test]
fn a_brain_names_another_mods_function_by_its_surface() {
    // A score that computes only, by its name or with its component, and a task.
    assert_eq!(
        bird_depending(["base-logic:flee_score", "idle", "home", "base-logic:graze"]),
        []
    );
    assert_eq!(
        bird_depending(["base-logic:Herd.flee_score", "idle", "home", "go"]),
        []
    );
    // A name its surface doesn't list, with the close one.
    assert_eq!(
        bird_depending(["base-logic:flee_scor", "idle", "home", "go"]),
        [(
            "P0480",
            "`base-logic` has no `pub` function `flee_scor`".to_string()
        )]
    );
    // A private function, and one of a component that isn't `pub`: not on the
    // surface.
    for name in ["base-logic:secret", "base-logic:hush"] {
        let e = bird_depending([name, "idle", "home", "go"]);
        assert_eq!(e.len(), 1, "{e:#?}");
        assert_eq!(e[0].0, "P0480", "{name}");
    }
    // Its shape, said at the brain file's name.
    assert_eq!(
        bird_depending(["base-logic:calm", "idle", "home", "go"]),
        [(
            "P0482",
            "`base-logic:calm` returns `bool`, so it is a condition, but here it is a consideration's input: a consideration needs a number.".to_string()
        )]
    );
    // A score its mod doesn't say computes only.
    assert_eq!(
        bird_depending(["base-logic:stir", "idle", "home", "go"]),
        [(
            "P0491",
            "`base-logic:stir` is a consideration here, so it can only work things out, and `base-logic` doesn't say it computes only".to_string()
        )]
    );
}

#[test]
fn another_mods_name_has_its_near_name_fix() {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let brain = bird_brain("base-logic:flee_scor", "idle", "home", "go");
    let src = format!("component Bird {{\n    needs brain: Brain\n{FITTING}\n}}\n");
    let mut db = db(
        &backend,
        &[("bird.pta", &src)],
        &[
            ("bird.brain.ron", &brain),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    );
    db.set_interfaces(vec![herd_surface(&backend, HERD)]);
    let d = db.build("game", &Default::default()).diagnostics;
    let e = d.iter().find(|d| d.is_error()).expect("an error");
    assert_eq!(e.file, "bird.brain.ron");
    assert_eq!(at(&brain, e), "base-logic:flee_scor");
    assert_eq!(
        e.help.as_deref(),
        Some(
            "Did you mean `flee_score`? Brain files are checked against the scripts they name, both ways."
        )
    );
    assert_eq!(e.fixes[0].title, "Use base-logic:flee_score");
    assert_eq!(e.fixes[0].edits[0].insert, "base-logic:flee_score");
}

// ---- creatures-1 item 9: a score calling another entity's function (engine E3) ------

#[test]
fn a_score_calls_another_entity_s_function_that_computes_only() {
    // The mod's own function on another entity is what its body does.
    let (_, d) = scoring(
        "if let p: Entity with Bird = brain.recall(@m:pal) { if p.Bird.even(2) { return 1.0 } }",
        "pub fn even(n: int) -> bool { return n == 0 }",
    );
    assert_eq!(coded(&d), []);
    // One that changes something is a change, said at the call, with what it does.
    let (src, d) = scoring(
        "if let p: Entity with Bird = brain.recall(@m:pal) { p.Bird.tidy() }",
        "var seen = 0\n    pub fn tidy() { seen += 1 }",
    );
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0491", "tidy"));
    let line = line_of(&src, "seen += 1");
    assert_eq!(
        e.help,
        Some(format!(
            "`tidy` changes `seen` (bird.pta line {line}). It runs for every drop the bird sees, {OFTEN}"
        ))
    );
}

/// The bird's score running `line`, in a mod that depends on `gauges` (a `Gauge`
/// whose `read` computes only and whose `nudge` changes it), on `backend`.
fn scoring_with_gauges(backend: &Arc<Backend>, line: &str) -> Vec<Diagnostic> {
    let mut dep = Db::new(Arc::clone(backend));
    dep.set_file(
        "scripts/gauge.pta",
        "pub component Gauge {
    var level = 3
    pub fn read() -> int { return level }
    pub fn nudge() { level += 1 }
}
"
        .to_string(),
    );
    let built = dep.build("gauges", &Default::default());
    assert!(!built.has_errors(), "{:#?}", built.diagnostics);
    let surface = dep.interface("gauges");
    assert!(
        surface.text.contains("read() -> int // computes only"),
        "{}",
        surface.text
    );
    let src = format!(
        "component Bird {{
    needs brain: Brain
    let home: Marker
    fn score(drop: ItemDrop) -> float {{
        {line}
        return 0.5
    }}
    fn idle() -> float {{ return 0.1 }}
    fn go(drop: Entity) -> Outcome {{ return .done }}
}}
"
    );
    let [s, i, t, k] = NAMES;
    let brain = bird_brain(s, i, t, k);
    let mut db = db(
        backend,
        &[("bird.pta", &src)],
        &[
            ("bird.brain.ron", &brain),
            ("bird.memories.ron", BIRD_MEMORIES),
        ],
    );
    db.set_interfaces(vec![surface]);
    db.build("game", &Default::default()).diagnostics
}

#[test]
fn a_score_calls_another_mod_s_function_its_surface_says_computes_only() {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    assert!(
        backend.resolved.calls_in_read,
        "the engine runs it in `read` mode (E3)"
    );
    let reads = "if let p: Entity with Gauge = brain.recall(@m:pal) { if p.Gauge.read() > 2 { return 1.0 } }";
    assert_eq!(coded(&scoring_with_gauges(&backend, reads)), []);
    // One its surface doesn't say computes only is a change.
    let nudges = "if let p: Entity with Gauge = brain.recall(@m:pal) { p.Gauge.nudge() }";
    let codes: Vec<&str> = scoring_with_gauges(&backend, nudges)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, ["P0491"]);
    // An engine that refuses a call in `read` mode: the read one is a change too.
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&engine::engine().expect("an engine"))
            .expect("the host bundle");
    bundle
        .description
        .kinds
        .get_mut("Entity")
        .and_then(|k| k.members.get_mut("call_on"))
        .expect("`Entity.call_on`")
        .call_modes
        .retain(|m| m != "read");
    let older = Arc::new(Backend::new(bundle).expect("a backend"));
    assert!(!older.resolved.calls_in_read);
    let codes: Vec<&str> = scoring_with_gauges(&older, reads)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, ["P0491"]);
}

/// A trait of the mod's, offered by a gem on the bird's entity: `gleam` computes
/// only, `polish` acts.
const SHINY: &str = "pub trait Shiny {
    fn gleam() -> float
    fn polish() acts
}

component Gem: Shiny {
    var polished = 0

    fn gleam() -> float {
        return 0.5
    }

    fn polish() acts {
        polished += 1
    }
}
";

#[test]
fn a_score_calls_a_trait_function_that_isnt_marked_acts() {
    // H3 through a trait (C16, provisional for the owner; trait-remainders): a call
    // through a trait counts as a change unless the trait leaves its function
    // unmarked, and the engine runs the callee in `read` mode. What it does today,
    // pinned.
    let checked = |line: &str| {
        let members = format!(
            "
    let home: Marker
    fn score(drop: ItemDrop) -> float {{
        if let s = entity.Shiny? {{
            {line}
        }}
        return 0.5
    }}
    fn idle() -> float {{ return 0.1 }}
    fn go(drop: Entity) -> Outcome {{ return .done }}"
        );
        let src = format!("component Bird {{\n    needs brain: Brain\n{members}\n}}\n");
        let brain = bird_brain(NAMES[0], NAMES[1], NAMES[2], NAMES[3]);
        let d = diagnostics(
            &[("bird.pta", &src), ("shiny.pta", SHINY)],
            &[
                ("bird.brain.ron", &brain),
                ("bird.memories.ron", BIRD_MEMORIES),
            ],
        );
        (src, d)
    };
    // Unmarked: it computes only, so a score may call it.
    let (_, d) = checked("return s.gleam()");
    assert_eq!(coded(&d), []);
    // Marked `acts`: a change, said at the call as a change in the score is.
    let (src, d) = checked("s.polish()");
    let (text, e) = the_error(&src, &d);
    assert_eq!((e.code, text), ("P0491", "s.polish()"));
    assert_eq!(e.message, COMPUTES);
    assert_eq!(
        e.help.as_deref(),
        Some(format!("It runs for every drop the bird sees, {OFTEN}").as_str())
    );
    // What offers the unmarked function is held to it where it is written.
    let changing = SHINY.replace(
        "    fn gleam() -> float {\n        return 0.5",
        "    fn gleam() -> float {\n        polished += 1\n        return 0.5",
    );
    let d = diagnostics(&[("shiny.pta", &changing)], &[]);
    let e: Vec<(&'static str, String)> = coded(&d);
    assert_eq!(
        e,
        [(
            "P0491",
            "`gleam` only works things out: `Shiny`'s `gleam` isn't marked `acts`, so it changes nothing."
                .to_string()
        )]
    );
}
