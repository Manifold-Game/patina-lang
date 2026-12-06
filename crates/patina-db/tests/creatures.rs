//! Rung 12, stage 7: what a creature's hooks cost in a mod's bytes (spec section
//! 4). Each row is the shipped bytes (the component without its two names
//! sections) one mod has more than another that differs from it by one thing, and
//! each is held to a gate set at what was measured plus a tenth, rounded down.
//! The mods' brain files name the hooks each has. Against Manifold's real host
//! bundle; without an engine it fails (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_sema::Assets;

#[path = "review_driver_support/engine.rs"]
mod engine;

/// The shipped bytes of mod `game` of one script `src`, its brain naming
/// `scores`, `conditions`, `targets` and `tasks`.
fn shipped(src: &str, hooks: &Hooks) -> i64 {
    use wasmparser::{Parser, Payload};
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(Arc::clone(&backend));
    let root = engine::root();
    let mut assets =
        Assets::parse(&std::fs::read_to_string(root.join("examples/assets.txt")).unwrap());
    if !hooks.is_empty() {
        assets.add_brain_data(patina_manifold::brain_defs::read(
            "bird.brain.ron",
            &brain(hooks),
            &backend.slots,
        ));
        assets.add_brain_data(patina_manifold::brain_defs::read(
            "bird.memories.ron",
            MEMORIES,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut assets);
    patina_manifold::assets::finish(&mut assets);
    db.set_assets(assets);
    db.set_uses(vec!["item.edit".into(), "item.give".into()]);
    db.set_file("scripts/bird.pta", src.to_string());
    let built = db.build("game", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{src}\n{errors:#?}");
    let linked = built.linked.expect("it links");
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    (linked.component.len() - names) as i64
}

/// What a brain names, by shape.
#[derive(Clone, Default)]
struct Hooks {
    scores: Vec<&'static str>,
    conditions: Vec<&'static str>,
    targets: Vec<&'static str>,
    tasks: Vec<&'static str>,
}

impl Hooks {
    fn is_empty(&self) -> bool {
        self.scores.is_empty()
            && self.conditions.is_empty()
            && self.targets.is_empty()
            && self.tasks.is_empty()
    }
}

const MEMORIES: &str = r#"[
    MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "game:pal", value: Entity, persist: true),
    MemoryKind(id: "game:fed", value: Tick),
    MemoryKind(id: "game:flock", value: EntityList(3)),
]"#;

/// A brain naming `h`: each score an activity's consideration over the drops it
/// sees; each condition a state's `enter`; each target a `MoveTo`'s and each task
/// a step of that state.
fn brain(h: &Hooks) -> String {
    let mut activities = String::new();
    for (k, s) in h.scores.iter().enumerate() {
        activities.push_str(&format!(
            "        (id: \"game:a{k}\", tree: \"game:t\", rank: Fixed(1), targets: Memory(\"game:seen\"),\n         considerations: [(input: Script(\"{s}\"), max: 1.0)]),\n"
        ));
    }
    let mut tasks: Vec<String> = h
        .targets
        .iter()
        .map(|t| format!("MoveTo(target: Script(\"{t}\"), stop_within: 1.0)"))
        .collect();
    tasks.extend(h.tasks.iter().map(|t| format!("Script(\"{t}\")")));
    let enter = h
        .conditions
        .iter()
        .map(|c| format!("enter: Script(\"{c}\"), "))
        .collect::<String>();
    format!(
        "Brain(\n    id: \"game:bird\",\n    senses: [Items(radius: 8.0, interval_ticks: 20, write: \"game:seen\", filter: Unreserved)],\n    memories: [\"game:seen\", \"game:pal\", \"game:fed\", \"game:flock\"],\n    kind: Some(Full(activities: [\n{activities}    ])),\n)\nStateTree(id: \"game:t\", root: State(name: \"go\", {enter}tasks: [{}]))\n",
        tasks.join(", ")
    )
}

/// A bird with `members`.
fn bird(members: &str) -> String {
    format!(
        "component Bird {{\n    needs brain: Brain\n    needs beak: Carrier\n    let nest: Container\n    let perch: Marker\n    let roost: Marker\n    var seen = 0\n    on use(other) {{ seen += 1 }}\n{members}}}\n"
    )
}

fn hooks(scores: &[&'static str], targets: &[&'static str], tasks: &[&'static str]) -> Hooks {
    Hooks {
        scores: scores.to_vec(),
        targets: targets.to_vec(),
        tasks: tasks.to_vec(),
        ..Hooks::default()
    }
}

const S0: &str = "    fn s0(drop: Entity) -> float {\n        if seen > 2 { return 1.0 }\n        return 0.5\n    }\n";
const S1: &str = "    fn s1(drop: Entity) -> float {\n        if seen > 4 { return 1.0 }\n        return 0.25\n    }\n";
const C0: &str = "    fn c0() -> bool {\n        return seen > 1\n    }\n";

/// A task `name` whose body is `body`.
fn task(name: &str, body: &str) -> String {
    format!("    fn {name}() -> Outcome {{\n{body}        return .done\n    }}\n")
}

/// A score `s0` over drops whose body starts with `body`.
fn drop_score(body: &str) -> String {
    format!(
        "    fn s0(drop: ItemDrop) -> float {{\n{body}        if seen > 2 {{ return 1.0 }}\n        return 0.5\n    }}\n"
    )
}

/// Each row: what, and its measured bytes.
fn rows() -> Vec<(&'static str, i64)> {
    let none = Hooks::default();
    let score = hooks(&["s0"], &[], &[]);
    let base = shipped(&bird(""), &none);
    let one_score = shipped(&bird(S0), &score);
    let wait = "        wait 1s\n";
    let t0 = task("t0", wait);
    let t1 = task("t1", wait);
    let with_task = |members: &str, tasks: &[&'static str]| {
        shipped(
            &bird(&format!("{S0}{members}")),
            &hooks(&["s0"], &[], tasks),
        )
    };
    let tasked = with_task(&t0, &["t0"]);
    // An entity task: `start`ed by `use`.
    let entity_task = "    fn fly() {\n        wait 2s\n        seen += 1\n    }\n    fn launch() { start fly() }\n";
    let mut out = vec![
        ("the hook entry and a first score", one_score - base),
        (
            "a score hook, further",
            shipped(&bird(&format!("{S0}{S1}")), &hooks(&["s0", "s1"], &[], &[])) - one_score,
        ),
        (
            "a condition hook, further",
            shipped(
                &bird(&format!("{S0}{C0}")),
                &Hooks {
                    scores: vec!["s0"],
                    conditions: vec!["c0"],
                    ..Hooks::default()
                },
            ) - one_score,
        ),
        (
            "a target hook from a setting, first",
            shipped(&bird(S0), &hooks(&["s0"], &["perch"], &[])) - one_score,
        ),
        (
            "a target hook from a setting, further",
            shipped(&bird(S0), &hooks(&["s0"], &["perch", "roost"], &[]))
                - shipped(&bird(S0), &hooks(&["s0"], &["perch"], &[])),
        ),
        (
            "a task hook (frames and wake), first, no entity task",
            tasked - one_score,
        ),
        (
            "a task hook, further",
            with_task(&format!("{t0}{t1}"), &["t0", "t1"]) - tasked,
        ),
        (
            "a task hook beside entity tasks, first",
            with_task(&format!("{entity_task}{t0}"), &["t0"])
                - shipped(&bird(&format!("{S0}{entity_task}")), &score),
        ),
        (
            "Outcome's failure and its fail code, more",
            with_task(
                &task(
                    "t0",
                    "        wait 1s\n        if seen > 9 { return .failed(.full) }\n",
                ),
                &["t0"],
            ) - tasked,
        ),
    ];
    // Memories.
    let recall = |n: usize| {
        let lines: String = (0..n)
            .map(|k| format!("        if let p = brain.recall(@game:pal) {{ if p == drop {{ return 0.{k} }} }}\n"))
            .collect();
        format!(
            "    fn s0(drop: Entity) -> float {{\n{lines}        if seen > 2 {{ return 1.0 }}\n        return 0.5\n    }}\n"
        )
    };
    out.push((
        "brain.recall (an Entity kind), first",
        shipped(&bird(&recall(1)), &score) - one_score,
    ));
    out.push((
        "brain.recall, further",
        shipped(&bird(&recall(2)), &score) - shipped(&bird(&recall(1)), &score),
    ));
    let remember = |n: usize| {
        let lines: String = (0..n)
            .map(|_| "        brain.remember(@game:pal, value: entity)\n")
            .collect();
        task("t0", &format!("{wait}{lines}"))
    };
    out.push((
        "brain.remember (an Entity kind), first",
        with_task(&remember(1), &["t0"]) - tasked,
    ));
    out.push((
        "brain.remember, further",
        with_task(&remember(2), &["t0"]) - with_task(&remember(1), &["t0"]),
    ));
    // Following the brain along, a tick and a list [creatures-1].
    let reading = |line: &str| {
        format!(
            "    fn s0(drop: Entity) -> float {{\n{line}        if seen > 2 {{ return 1.0 }}\n        return 0.5\n    }}\n"
        )
    };
    out.push((
        "brain.activity, first",
        shipped(
            &bird(&reading(
                "        if brain.activity == @game:a0 { return 0.9 }\n",
            )),
            &score,
        ) - one_score,
    ));
    out.push((
        "brain.target, first",
        shipped(
            &bird(&reading("        if brain.target == drop { return 0.9 }\n")),
            &score,
        ) - one_score,
    ));
    out.push((
        "brain.keep_awake = …, first",
        with_task(
            &task("t0", &format!("{wait}        brain.keep_awake = true\n")),
            &["t0"],
        ) - tasked,
    ));
    out.push((
        "a tick memory, remembered and recalled, first",
        with_task(
            &task(
                "t0",
                &format!("{wait}        brain.remember(@game:fed, value: 0s)\n        let ago = brain.recall(@game:fed) ?? 1h\n        if ago > 5s {{ seen += 1 }}\n"),
            ),
            &["t0"],
        ) - tasked,
    ));
    out.push((
        "a list memory, remembered and recalled, first",
        with_task(
            &task(
                "t0",
                &format!("{wait}        brain.remember(@game:flock, value: [entity])\n        let flock = brain.recall(@game:flock) ?? []\n        seen += flock.count\n"),
            ),
            &["t0"],
        ) - tasked,
    ));
    let changed = "    on brain.activity_changed(from: Activity?, to: Activity?) {\n        seen += 1\n    }\n";
    out.push((
        "on brain.activity_changed, first",
        shipped(&bird(&format!("{S0}{changed}")), &score) - one_score,
    ));
    // A drop's reads.
    let kind = |n: usize| {
        let lines: String = [
            "        if drop.kind == @base:diamond { return 0.9 }\n",
            "        if drop.kind == @base:glass_bead { return 0.8 }\n",
        ][..n]
            .concat();
        drop_score(&lines)
    };
    let plain_drop = shipped(&bird(&drop_score("")), &score);
    out.push((
        "ItemDrop.kind, first",
        shipped(&bird(&kind(1)), &score) - plain_drop,
    ));
    out.push((
        "ItemDrop.kind, further",
        shipped(&bird(&kind(2)), &score) - shipped(&bird(&kind(1)), &score),
    ));
    out.push((
        "ItemDrop.dropped_by, first",
        shipped(
            &bird(&drop_score(
                "        if drop.dropped_by == none { return 0.7 }\n",
            )),
            &score,
        ) - plain_drop,
    ));
    // The carry and the nest.
    let held_drop =
        "        defer { beak.drop_here() }\n        let loot = beak.held ?? return .failed\n";
    let put = "        nest.put(beak.take()) ?? return .failed(.full)\n";
    let carry = with_task(&task("t0", held_drop), &["t0"]);
    let carry_put = with_task(&task("t0", &format!("{held_drop}{put}")), &["t0"]);
    out.push((
        "Carrier.held and drop_here, first",
        carry - with_task(&task("t0", ""), &["t0"]),
    ));
    out.push(("Carrier.take with Container.put, first", carry_put - carry));
    out.push((
        "Container.put, further",
        with_task(&task("t0", &format!("{held_drop}{put}{put}")), &["t0"]) - carry_put,
    ));
    out.push((
        "Container.put_or_drop beside put, more",
        with_task(
            &task(
                "t0",
                &format!("{held_drop}{put}        nest.put_or_drop(beak.take())\n"),
            ),
            &["t0"],
        ) - carry_put,
    ));
    // A gift.
    out.push((
        "on given(stack, by: Player), handed to put_or_drop",
        shipped(
            &bird(&format!(
                "{S0}    on given(stack: ItemStack, by: Player) {{\n        nest.put_or_drop(stack)\n    }}\n"
            )),
            &score,
        ) - one_score,
    ));
    // A look and a play.
    let here = "        let here = entity.position\n        if here.x > 1000m { return .failed }\n";
    let look = |n: usize| {
        task(
            "t0",
            &format!("{here}{}", "        entity.look_at(here)\n".repeat(n)),
        )
    };
    out.push((
        "look_at, first",
        with_task(&look(1), &["t0"]) - with_task(&look(0), &["t0"]),
    ));
    out.push((
        "look_at, further",
        with_task(&look(2), &["t0"]) - with_task(&look(1), &["t0"]),
    ));
    let play = |n: usize| {
        task(
            "t0",
            &"        play_animation(@game:magpie_tuck)\n".repeat(n),
        )
    };
    out.push((
        "play_animation, first",
        with_task(&play(1), &["t0"]) - with_task(&play(0), &["t0"]),
    ));
    out.push((
        "play_animation, further",
        with_task(&play(2), &["t0"]) - with_task(&play(1), &["t0"]),
    ));
    out
}

/// The example's mod, shipped, as the ladder builds it.
fn the_magpie() -> (&'static str, i64) {
    let root = engine::root();
    let folder = root.join("examples/scripts/07-creature-hook");
    let src = std::fs::read_to_string(folder.join("magpie.pta")).unwrap();
    let backend = engine::backend().expect("an engine");
    let mut db = Db::new(Arc::clone(&backend));
    let mut assets =
        Assets::parse(&std::fs::read_to_string(root.join("examples/assets.txt")).unwrap());
    for name in ["magpie.brain.ron", "magpie.memories.ron"] {
        let text = std::fs::read_to_string(folder.join(name)).unwrap();
        assets.add_brain_data(patina_manifold::brain_defs::read(
            name,
            &text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut assets);
    patina_manifold::assets::finish(&mut assets);
    db.set_assets(assets);
    db.set_file("scripts/magpie.pta", src);
    let built = db.build("game", &Default::default());
    let linked = built.linked.expect("the magpie links");
    let shipped = patina_manifold::ship::without_names(&linked.component).expect("it reads back");
    ("the magpie's mod", shipped.len() as i64)
}

/// The gates, each the measured bytes plus a tenth, rounded down, set in the
/// commit that measured them (against engine `3d6c4da4b0`).
const GATES: &[(&str, i64)] = &[
    ("the hook entry and a first score", 2556), // measured 2324
    ("a score hook, further", 581),             // measured 529
    ("a condition hook, further", 422),         // measured 384
    // r5/engine-fixes (2026-12-05): a perch is the engine's entity reference, and
    // read unset (or gone) it fails the run naming it (851 and 535 before, measured
    // 774 and 487).
    ("a target hook from a setting, first", 1031), // measured 938
    ("a target hook from a setting, further", 675), // measured 614
    ("a task hook (frames and wake), first, no entity task", 4297), // measured 3907
    ("a task hook, further", 2361),                // measured 2147
    ("a task hook beside entity tasks, first", 3539), // measured 3218
    // measured 44: from perf-opt-1 the build without the failure folds its
    // constant checks further than the one with it (37 before; both smaller).
    ("Outcome's failure and its fail code, more", 48),
    ("brain.recall (an Entity kind), first", 1118), // measured 1017
    ("brain.recall, further", 80),                  // measured 73
    ("brain.remember (an Entity kind), first", 1118), // measured 1017
    ("brain.remember, further", 48),                // measured 44
    // creatures-1, against engine `7dca445032`.
    ("brain.activity, first", 407),       // measured 370
    ("brain.target, first", 434),         // measured 395
    ("brain.keep_awake = …, first", 713), // measured 649
    ("a tick memory, remembered and recalled, first", 1779), // measured 1618
    ("a list memory, remembered and recalled, first", 1896), // measured 1724
    ("on brain.activity_changed, first", 489), // measured 445
    ("ItemDrop.kind, first", 2042),       // measured 1857
    ("ItemDrop.kind, further", 73),       // measured 67
    ("ItemDrop.dropped_by, first", 1351), // measured 1229
    ("Carrier.held and drop_here, first", 1395), // measured 1269
    ("Carrier.take with Container.put, first", 3635), // measured 3305
    ("Container.put, further", 130),      // measured 118 (r5 merge: was 100)
    ("Container.put_or_drop beside put, more", 1713), // measured 1558
    ("on given(stack, by: Player), handed to put_or_drop", 4260), // measured 3873
    ("look_at, first", 4392),             // measured 3993 (re-set by the orchestrator)
    ("look_at, further", 17),             // measured 16
    ("play_animation, first", 911),       // measured 829
    ("play_animation, further", 16),      // measured 15
    ("the magpie's mod", 39542),          // measured 35948 (re-set by the orchestrator)
];

#[test]
fn what_creatures_cost_in_bytes() {
    let mut all = rows();
    all.push(the_magpie());
    for (what, bytes) in &all {
        let gate = GATES.iter().find(|(w, _)| w == what).map(|(_, g)| *g);
        eprintln!("bytes: {what}: {bytes} (gate {gate:?})");
    }
    for (what, bytes) in &all {
        let Some(gate) = GATES.iter().find(|(w, _)| w == what).map(|(_, g)| *g) else {
            panic!("`{what}` has no gate");
        };
        assert!(
            *bytes <= gate,
            "{what}: {bytes} bytes, over its gate of {gate}"
        );
    }
}

// ---- The example's mistakes, against their expectations --------------------------

/// The first error of the example built with the mistake `name` in place of the
/// file it stands in for, as (line, token, message, help, fix title, the fixed
/// text), and the file's text.
fn first_error(name: &str) -> (u64, String, String, String, String, String) {
    let root = engine::root();
    let folder = root.join("examples/scripts/07-creature-hook");
    let read = |f: &str| std::fs::read_to_string(folder.join(f)).unwrap();
    let backend = engine::backend().expect("an engine");
    let (script, brain, mistake_file) = match name.rsplit_once('.').map(|(_, e)| e) {
        Some("ron") => (
            read("magpie.pta"),
            read(&format!("mistakes/{name}")),
            name.to_string(),
        ),
        _ => (
            read(&format!("mistakes/{name}")),
            read("magpie.brain.ron"),
            "magpie.pta".to_string(),
        ),
    };
    let brain_name = if name.ends_with(".ron") {
        name
    } else {
        "magpie.brain.ron"
    };
    let build = |script: &str, brain: &str| {
        let mut db = Db::new(Arc::clone(&backend));
        let mut assets =
            Assets::parse(&std::fs::read_to_string(root.join("examples/assets.txt")).unwrap());
        for (file, text) in [
            (brain_name, brain),
            ("magpie.memories.ron", &read("magpie.memories.ron")),
        ] {
            assets.add_brain_data(patina_manifold::brain_defs::read(
                file,
                text,
                &backend.slots,
            ));
        }
        patina_manifold::brain_defs::add_engine_kinds(&mut assets);
        patina_manifold::assets::finish(&mut assets);
        db.set_assets(assets);
        db.set_file("scripts/magpie.pta", script.to_string());
        db.build("game", &Default::default()).diagnostics
    };
    let d = build(&script, &brain);
    let e = d.iter().find(|d| d.is_error()).expect("an error").clone();
    let text = if e.file.ends_with(".ron") {
        &brain
    } else {
        &script
    };
    assert!(
        e.file.ends_with(&mistake_file) || e.file.ends_with(brain_name),
        "{}",
        e.file
    );
    let line = patina_syntax::LineIndex::new(text)
        .line_col(e.range.start)
        .line as u64;
    let token = text[e.range.start as usize..e.range.end as usize].to_string();
    let fix = e.fixes.first().expect("a fix");
    let mut fixed = text.to_string();
    for edit in fix.edits.iter().rev() {
        fixed.replace_range(
            edit.range.start as usize..edit.range.end as usize,
            &edit.insert,
        );
    }
    // The fixed file checks.
    let after = if e.file.ends_with(".ron") {
        build(&script, &fixed)
    } else {
        build(&fixed, &brain)
    };
    assert!(
        !after.iter().any(|d| d.is_error()),
        "{name} fixed: {:#?}",
        after.iter().filter(|d| d.is_error()).collect::<Vec<_>>()
    );
    (
        line,
        token,
        e.message.clone(),
        e.help.clone().unwrap_or_default(),
        fix.title.clone(),
        fixed,
    )
}

#[test]
fn the_mistakes_are_said_as_their_expectations_say() {
    let root = engine::root();
    for name in ["g1.pta", "g2.pta", "g3.ron"] {
        let stem = name.split('.').next().unwrap();
        let expect: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(root.join(format!(
                "examples/scripts/07-creature-hook/mistakes/{stem}.expect.json"
            )))
            .unwrap(),
        )
        .unwrap();
        let (line, token, message, help, fix, _) = first_error(name);
        assert_eq!(line, expect["line"].as_u64().unwrap(), "{name}");
        assert_eq!(token, expect["token"].as_str().unwrap(), "{name}");
        assert_eq!(message, expect["message"].as_str().unwrap(), "{name}");
        assert_eq!(help, expect["help"].as_str().unwrap(), "{name}");
        assert_eq!(fix, expect["fix"].as_str().unwrap(), "{name}");
    }
}
