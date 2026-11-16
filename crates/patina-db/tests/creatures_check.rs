//! Rung 12, stages 2 and 3: a creature's hooks against Manifold's real host bundle
//! [H1 to H7]. A brain file names script code with `Script("name")`; the checker
//! reads the mod's brain files and checks both ways: each name against the mod's
//! components, each function against the shape of the place that names it.
//! Without an engine it fails (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic, Severity};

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
        assets.add_brain_data(patina_manifold::brain_defs::read(file, text));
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
    memories: ["m:seen", "m:pal", "m:spot", "m:count", "m:when"],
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

#[test]
fn a_world_hook_and_an_event_slot_are_left_out_with_words() {
    let (_, _, d) = bird(FITTING, ["score", "world.Seasons.idle", "home", "go"]);
    assert_eq!(
        coded(&d),
        [(
            "P0484",
            "a world component's hook (`world.Seasons.idle`) isn't built in this compiler yet"
                .to_string()
        )]
    );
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
    assert_eq!(
        coded(&d),
        [(
            "P0484",
            "a brain hearing a script's event (`called`) isn't built in this compiler yet"
                .to_string()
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

/// A bird whose `idle` score runs `line` first.
fn bird_doing(line: &str) -> Vec<(&'static str, String)> {
    let body = FITTING.replace(
        "fn idle() -> float { return 0.1 }",
        &format!("fn idle() -> float {{\n        {line}\n        return 0.1\n    }}"),
    );
    coded(&bird(&body, NAMES).2)
}

#[test]
fn recall_and_remember_are_typed_by_the_kind() {
    for ok in [
        "if let pal = brain.recall(@m:pal) { if pal == entity { return 1.0 } }",
        "if let p = brain.recall(@m:spot) { let q: Vec3 = p }",
        "let n: int? = brain.recall(@m:count)",
        "brain.remember(@m:pal, value: entity)",
        "brain.remember(@m:spot, value: entity.position, for: 5s)",
        "brain.forget(@m:count)",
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
    assert_eq!(
        bird_doing("let w = brain.recall(@m:when)"),
        [(
            "P0488",
            "`m:when` remembers a tick, which this compiler can't read or write yet".to_string()
        )]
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
/// [H4]. The engine publishes them in `host.json` with E10; until then the prelude
/// spells them by hand, and this reads the engine's own `FailCode` instead, so the
/// hand list fails here the moment the two disagree (`docs/limits.md`).
#[test]
fn fail_is_the_engines_fail_codes() {
    let engine = engine::engine().expect("an engine checkout");
    let prelude = read("crates/patina-manifold/prelude/manifold.pta");
    let ours: Vec<String> = prelude
        .lines()
        .find_map(|l| l.strip_prefix("enum Fail {"))
        .expect("the prelude's `enum Fail`")
        .trim_end_matches('}')
        .split(',')
        .map(|c| c.trim().to_string())
        .collect();
    let host: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(engine.join("crates/manifold-wasm-abi/wit/host.json")).unwrap(),
    )
    .unwrap();
    let theirs: Vec<String> = match host["exports"]["brain_hooks"]["fail_codes"].as_array() {
        // E10's table: by code.
        Some(table) => {
            let mut rows: Vec<(u64, String)> = table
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
            rows.into_iter().map(|(_, n)| n).collect()
        }
        // Until E10: the enum, in its order, snake case.
        None => {
            let src = std::fs::read_to_string(engine.join("crates/manifold-ai/src/api/trace.rs"))
                .unwrap();
            let body = src
                .split_once("pub enum FailCode {")
                .expect("the engine's `FailCode`")
                .1
                .split_once('}')
                .unwrap()
                .0;
            body.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with("//"))
                .map(|l| {
                    let name = l.trim_end_matches(',');
                    let mut out = String::new();
                    for (i, c) in name.chars().enumerate() {
                        if c.is_ascii_uppercase() && i > 0 {
                            out.push('_');
                        }
                        out.push(c.to_ascii_lowercase());
                    }
                    out
                })
                .collect()
        }
    };
    assert_eq!(ours, theirs);
}

#[test]
fn entities_and_items_compare() {
    for line in [
        "if brain.recall(@m:pal) == entity { return 1.0 }",
        "if @base:diamond == @base:glass_bead { return 1.0 }",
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
