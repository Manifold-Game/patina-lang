//! Rung 11, stage 7: what blocks cost in a mod's bytes (spec section 4). Each row
//! is the shipped bytes (the component without its two names sections) one mod
//! has more than another that differs from it by one thing, and each is held to a
//! gate set at what was measured plus a tenth, rounded down. Against Manifold's
//! real host bundle; without an engine it fails
//! (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_sema::Assets;

#[path = "review_driver_support/engine.rs"]
mod engine;

const BLOOM_DEF: &str = r#"Block(
    name: "m:bloom",
    properties: [(name: "stage", kind: Int(min: 0, max: 4), default: 0)],
    settings: { "grow_time": 480.0 },
    traits: { "manifold:usable": true },
)"#;
const BUD_DEF: &str = r#"Block(
    name: "m:bud",
    properties: [(name: "open", kind: Bool, default: false)],
)"#;
const BELT_DEF: &str = r#"Block(
    name: "m:belt",
    properties: [(name: "frozen", kind: Bool, default: false)],
)"#;
const NIGHTBLOOM_DEF: &str = r#"Block(
    name: "m:nightbloom",
    properties: [(name: "stage", kind: Int(min: 0, max: 4), default: 0)],
    settings: { "grow_time": 480.0 },
    traits: { "manifold:usable": true },
)"#;
const TRAIT: &str = "pub trait Freezable {
    fn freeze(duration: time) acts
    event thawed()
}
";

/// The shipped bytes of the mod `m` of `files`.
fn shipped(files: &[(&str, &str)]) -> i64 {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    shipped_with(&backend, files)
}

fn shipped_with(backend: &Arc<patina_manifold::Backend>, files: &[(&str, &str)]) -> i64 {
    use wasmparser::{Parser, Payload};
    let mut db = Db::new(Arc::clone(backend));
    let mut assets =
        Assets::parse("item m:petal\nitem m:night_petal\nblock m:water\nblock m:grass\n");
    for (file, text) in [
        ("bloom.ron", BLOOM_DEF),
        ("bud.ron", BUD_DEF),
        ("belt.ron", BELT_DEF),
        ("nightbloom.ron", NIGHTBLOOM_DEF),
    ] {
        assets.add_block(patina_manifold::block_defs::read(file, text).expect("a definition"));
    }
    db.set_assets(assets);
    db.set_uses(vec!["item.give".into(), "build.state".into()]);
    for (name, text) in files {
        db.set_file(&format!("scripts/{name}"), text.to_string());
    }
    let built = db.build("m", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{files:?}\n{errors:#?}");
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

/// A bloom whose timer runs `body`, with `members` beside it.
fn bloom(body: &str, members: &str) -> String {
    format!(
        "block Bloom {{\n    let grow_time = 8min\n\n    on every ~grow_time {{\n{body}        return\n    }}\n{members}}}\n"
    )
}

/// A bloom whose `use` runs `body`.
fn bloom_use(body: &str) -> String {
    bloom(
        "",
        &format!("\n    on use(player: Player) {{\n{body}        return\n    }}\n"),
    )
}

/// A belt offering the trait or not (`head`), whose `freeze` runs `body`, with
/// `members` beside it.
fn belt(head: &str, body: &str, members: &str) -> String {
    let acts = if head.is_empty() { "" } else { " acts" };
    format!(
        "block Belt{head} {{\n    fn freeze(duration: time){acts} {{\n        block.frozen = true\n{body}    }}\n{members}}}\n"
    )
}

/// Each row: what, and its measured bytes.
fn rows() -> Vec<(&'static str, i64)> {
    let one = |s: &str| vec![("b.pta", s.to_string())];
    let files = |v: &Vec<(&str, String)>| -> Vec<(String, String)> {
        v.iter().map(|(n, t)| (n.to_string(), t.clone())).collect()
    };
    let size = |v: Vec<(&str, String)>| {
        let f = files(&v);
        let refs: Vec<(&str, &str)> = f.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
        shipped(&refs)
    };
    let bud = "block Bud {\n    on every 10min {\n        return\n    }\n}\n";
    let component = "component C {\n    on use(player: Player) {\n        return\n    }\n}\n";
    let timer0 = bloom("", "");
    let read = |n: usize| {
        bloom(
            &(0..n)
                .map(|k| format!("        if block.stage == {k} {{ return }}\n"))
                .collect::<String>(),
            "",
        )
    };
    let write = |n: usize| {
        bloom(
            &(0..n)
                .map(|k| format!("        block.stage = {}\n", k + 1))
                .collect::<String>(),
            "",
        )
    };
    let lines = |line: &str, n: usize| bloom(&line.repeat(n), "");
    let near = "        if block.near(@m:water, within: 4) { return }\n";
    let block_at = "        if world.block_at(block.position) == @m:water { return }\n";
    let is_empty = "        if world.is_empty(block.position) { return }\n";
    let set_block = "        world.set_block(block.position.above, to: @m:bloom) ?? return\n";
    let night = "        if world.clock.is_night { return }\n";
    let random = |n: usize| {
        let mut s = String::new();
        for k in 0..n {
            s.push_str(&format!(
                "        if random(in: 1..{}) == 2 {{ return }}\n",
                k + 3
            ));
        }
        bloom(&s, "")
    };
    let offset = "        if (block.position + random_offset(within: 2)).x == 0 { return }\n";
    let plain_offset = "        if block.position.x == 0 { return }\n";
    let task = "        start thaw_in(duration)\n";
    let thaw = "\n    fn thaw_in(duration: time) {\n        wait duration\n        block.frozen = false\n    }\n";

    let mut out = vec![
        (
            "a block (the handler system), first",
            size(vec![("b.pta", component.into()), ("c.pta", timer0.clone())])
                - size(one(component)),
        ),
        (
            "a block, a further type",
            size(vec![("b.pta", timer0.clone()), ("c.pta", bud.into())]) - size(one(&timer0)),
        ),
        (
            "a property read, first",
            size(one(&read(1))) - size(one(&timer0)),
        ),
        (
            "a property read, further",
            size(one(&read(2))) - size(one(&read(1))),
        ),
        (
            "a property write, first",
            size(one(&write(1))) - size(one(&timer0)),
        ),
        (
            "a property write, further",
            size(one(&write(2))) - size(one(&write(1))),
        ),
        (
            "a block timer, further",
            size(one(&bloom(
                "",
                "\n    on every 20min {\n        return\n    }\n",
            ))) - size(one(&timer0)),
        ),
        (
            "on catch_up",
            size(one(&bloom(
                "",
                "\n    on catch_up(missed: int, away: time) {\n        return\n    }\n",
            ))) - size(one(&timer0)),
        ),
        (
            "a block's on use(player)",
            size(one(&bloom_use(""))) - size(one(&timer0)),
        ),
    ];
    // The polish list's one helper per mod: a property of a second type, read or
    // written beside the first type's (today each type and name has its own).
    let bud_with = |body: &str| {
        format!("block Bud {{\n    on every 10min {{\n{body}        return\n    }}\n}}\n")
    };
    out.push((
        "a property read, a further type",
        size(vec![
            ("b.pta", read(1)),
            ("c.pta", bud_with("        if block.open { return }\n")),
        ]) - size(vec![("b.pta", read(1)), ("c.pta", bud_with(""))]),
    ));
    out.push((
        "a property write, a further type",
        size(vec![
            ("b.pta", write(1)),
            ("c.pta", bud_with("        block.open = true\n")),
        ]) - size(vec![("b.pta", write(1)), ("c.pta", bud_with(""))]),
    ));
    for (first, further, line) in [
        ("world.block_at, first", "world.block_at, further", block_at),
        ("world.is_empty, first", "world.is_empty, further", is_empty),
        (
            "world.set_block, first",
            "world.set_block, further",
            set_block,
        ),
        ("block.near, first", "block.near, further", near),
        (
            "world.clock.is_night, first",
            "world.clock.is_night, further",
            night,
        ),
        // blocks-1 [B6].
        (
            "world.can_edit, first",
            "world.can_edit, further",
            "        if world.can_edit(block.position.above) { return }\n",
        ),
        (
            "world.break_block, first",
            "world.break_block, further",
            "        world.break_block(block.position.above) ?? return\n",
        ),
        (
            "a block read as a type, first",
            "a block read as a type, further",
            "        if let b = world.block_at(block.position.above, as: @m:bloom) {\n            if b.stage == 2 { return }\n        }\n",
        ),
    ] {
        let a = size(one(&lines(line, 1))) - size(one(&timer0));
        let b = size(one(&lines(line, 2))) - size(one(&lines(line, 1)));
        out.push((first, a));
        out.push((further, b));
    }
    out.push((
        "random(in:), first",
        size(one(&random(1))) - size(one(&timer0)),
    ));
    out.push((
        "random(in:), further",
        size(one(&random(2))) - size(one(&random(1))),
    ));
    out.push((
        "random_offset",
        size(one(&lines(offset, 1))) - size(one(&lines(plain_offset, 1))),
    ));
    // blocks-1 [B7]: what a drop costs beside a mint, against a gift.
    out.push((
        "world.drop, beside a mint",
        size(one(&bloom_use(
            "        world.drop(ItemStack.mint(@m:petal, count: 2, reason: \"picked\"), at: block.position)\n",
        ))) - size(one(&bloom_use(""))),
    ));
    // blocks-1 [B1, B3]: a block's placement, break and neighbour's change.
    for (what, handler) in [
        ("on placed(by)", "on placed(by: Player?)"),
        ("on broken(by)", "on broken(by: Player?)"),
        (
            "on neighbour_changed(at, was, now, by)",
            "on neighbour_changed(at: BlockPos, was: Block, now: Block, by: Player?)",
        ),
    ] {
        out.push((
            what,
            size(one(&bloom(
                "",
                &format!("\n    {handler} {{\n        return\n    }}\n"),
            ))) - size(one(&timer0)),
        ));
    }
    out.push((
        "ItemStack.mint and player.receive",
        size(one(&bloom_use(
            "        player.receive(ItemStack.mint(@m:petal, count: 2, reason: \"picked\"))\n",
        ))) - size(one(&bloom_use(""))),
    ));
    let trait_file = ("t.pta", TRAIT.to_string());
    out.push((
        "a block offering a trait",
        size(vec![
            trait_file.clone(),
            ("b.pta", belt(": Freezable", "", "")),
        ]) - size(vec![trait_file.clone(), ("b.pta", belt("", "", ""))]),
    ));
    out.push((
        "a task on a block",
        size(vec![
            trait_file.clone(),
            ("b.pta", belt(": Freezable", task, thaw)),
        ]) - size(vec![
            trait_file.clone(),
            ("b.pta", belt(": Freezable", "", "")),
        ]),
    ));
    // The polish list's settle routine: a mod's entity tasks and its block tasks
    // each settle in a loop of their own. What a task on a block costs a mod that
    // has entity tasks already, beside an entity task's own first cost.
    let ticker = |task: bool| {
        let (fns, start) = if task {
            (
                "    fn later() {\n        wait 1s\n    }\n\n",
                "        start later()\n",
            )
        } else {
            ("", "")
        };
        format!(
            "component Ticker {{\n    var ticks = 0\n\n{fns}    on use(player: Player) {{\n        ticks += 1\n{start}    }}\n}}\n"
        )
    };
    out.push((
        "an entity task, first",
        size(vec![("e.pta", ticker(true))]) - size(vec![("e.pta", ticker(false))]),
    ));
    out.push((
        "a task on a block, beside entity tasks",
        size(vec![
            trait_file.clone(),
            ("e.pta", ticker(true)),
            ("b.pta", belt(": Freezable", task, thaw)),
        ]) - size(vec![
            trait_file.clone(),
            ("e.pta", ticker(true)),
            ("b.pta", belt(": Freezable", "", "")),
        ]),
    ));
    out.push((
        "emit from a block",
        size(vec![
            trait_file.clone(),
            ("b.pta", belt(": Freezable", "        emit thawed()\n", "")),
        ]) - size(vec![
            trait_file.clone(),
            ("b.pta", belt(": Freezable", "", "")),
        ]),
    ));
    out
}

/// The examples' mods, shipped: the nightbloom's and the conveyor's.
fn examples() -> Vec<(&'static str, i64)> {
    // The examples' scripts with this mod's keys.
    let nightbloom = include_str!("../../../examples/scripts/06-crops/nightbloom.pta")
        .replace("@game:", "@m:")
        .replace("@base:", "@m:");
    let conveyor =
        include_str!("../../../examples/scripts/09-freeze-spell/beltworks__conveyor.pta")
            .replace("block Conveyor", "block Belt");
    vec![
        ("the nightbloom's mod", shipped(&[("b.pta", &nightbloom)])),
        (
            "the conveyor's mod",
            // With the example's own trait, which its conveyor offers whole
            // (`thaw`, required since base-logic 0.3.0).
            shipped(&[
                (
                    "t.pta",
                    include_str!("../../../examples/scripts/09-freeze-spell/base__freezable.pta"),
                ),
                ("b.pta", &conveyor),
            ]),
        ),
    ]
}

/// The gates, each the measured bytes plus a tenth, rounded down, set in the
/// commit that measured them (against engine `bc0cc1761`).
const GATES: &[(&str, i64)] = &[
    ("a block (the handler system), first", 3774), // measured 3431
    ("a block, a further type", 1467),             // measured 1334
    ("a property read, first", 1948),              // measured 1771
    ("a property read, further", 27),              // measured 25
    ("a property write, first", 2921),             // measured 2656
    ("a property write, further", 8),              // measured 8
    ("a property read, a further type", 887),      // measured 807 (stage 10)
    ("a property write, a further type", 1403),    // measured 1276 (stage 10)
    ("a block timer, further", 1084),              // measured 986
    // Re-set by the orchestrator, 2026-11-17: since rung 13 a block mod walks only
    // the host events it declares, so the first catch-up and use pay for walking
    // theirs, which every mod's shared walker held before. Each mod is smaller:
    // 9,318, 10,949 and 12,350 bytes shipped (a timer only, with a catch-up, with a
    // use), from 12,997, 14,348 and 15,492.
    ("on catch_up", 1794),              // measured 1631 (1343 before)
    ("a block's on use(player)", 3335), // measured 3032 (2493 before)
    ("world.block_at, first", 2354),    // measured 2140
    ("world.block_at, further", 79),    // measured 72
    ("world.is_empty, first", 613),     // measured 558
    ("world.is_empty, further", 39),    // measured 36
    ("world.set_block, first", 2638),   // measured 2399
    ("world.set_block, further", 71),   // measured 65
    ("block.near, first", 1272),        // measured 1157
    ("block.near, further", 27),        // measured 25
    // r5/blocks, 2026-12-05: a timer opening with a check of the world alone has
    // the check made a function of its own, asked once for each world in a record
    // before the cells run (Blocks' engine note, docs/decisions.md): 347 bytes more than
    // the check read in each cell's code alone (435, gate 478 before). r6/block-pause,
    // 2026-12-05: the engine holds the timer in a world where the check returns
    // (`block-ticks.pause-in`), and the check is asked again when the held timer
    // would have run (`BlockTimerHeld`; `resume-in`): 1,321 bytes more (782, gate
    // 860 before).
    ("world.clock.is_night, first", 2314), // measured 2103
    ("world.clock.is_night, further", 19), // measured 18
    ("random(in:), first", 572),           // measured 520
    ("random(in:), further", 75),          // measured 69
    ("random_offset", 602),                // measured 548
    ("ItemStack.mint and player.receive", 1837), // measured 1670
    ("a block offering a trait", 4082),    // measured 3711
    // N06 (batch A, 2026-11-19): a block's task claims the payload shapes it reads,
    // `block-task-spawn`, `due-block-tasks`, `due-tasks`, `task-pause` and
    // `task-spawn` (255 bytes, 8,769 before them; gate 8,906 before).
    ("a task on a block", 9926),                      // measured 9024
    ("an entity task, first", 4712),                  // measured 4284 (stage 10)
    ("a task on a block, beside entity tasks", 4313), // measured 3921 (stage 10)
    ("emit from a block", 992),                       // measured 902
    // blocks-1: measured against engine `7dca445032`. A timer's cells each run in a
    // nested run of their own since blocks-1 (D06): "a block timer, further" 1,014
    // and "on catch_up" 1,661 (986 and 1,631 before).
    // r8 (2026-12-05): an edit's refusals say "the mod, or the player whose run it
    // acts as" (B6) only in a mod whose code acts as the run's player (`set_block`,
    // `break_block`, `can_edit`, a fill); any other block mod says the mod's words
    // as before B6. Those longer words, 69 bytes, moved from every block mod (the
    // handler system's first 3,479 before) into these three rows: `can_edit` 675 and
    // `break_block` 1,049 before (`set_block`, 2,421 before, is within its gate).
    ("world.can_edit, first", 818),                   // measured 744
    ("world.can_edit, further", 56),                  // measured 51
    ("world.break_block, first", 1229),               // measured 1118
    ("world.break_block, further", 52),               // measured 48
    ("a block read as a type, first", 3467),          // measured 3152
    ("a block read as a type, further", 74),          // measured 68
    ("world.drop, beside a mint", 2449),              // measured 2227
    ("on placed(by)", 3873),                          // measured 3521
    ("on broken(by)", 3880),                          // measured 3528
    ("on neighbour_changed(at, was, now, by)", 4922), // measured 4475
    ("the nightbloom's mod", 29656),                  // measured 26960
    ("the conveyor's mod", 23810),                    // measured 21646
];

#[test]
fn what_blocks_cost_in_bytes() {
    let mut all = rows();
    all.extend(examples());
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

/// A block mod walks only the kinds of host event it declares (its uses, timers,
/// catch-ups and raised events): the engine adding a kind moves none of its bytes
/// (rung 13, after engine stage 2).
#[test]
fn a_block_mods_bytes_do_not_grow_with_the_engines_kinds_of_host_event() {
    let (Some(real), Some(more)) = (engine::backend(), engine::with_more_host_events(8)) else {
        return;
    };
    let bloom = bloom(
        "",
        "\n    on use(player: Player) {\n        return\n    }\n\n    on catch_up(missed: int, away: time) {\n        return\n    }\n",
    );
    let belt = belt(": Freezable", "        emit thawed()\n", "");
    let files = [
        ("bloom.pta", bloom.as_str()),
        ("t.pta", TRAIT),
        ("b.pta", belt.as_str()),
    ];
    let (a, b) = (shipped_with(&real, &files), shipped_with(&more, &files));
    eprintln!("a block mod: {a} against the engine, {b} with eight more kinds");
    assert_eq!(a, b);
}
