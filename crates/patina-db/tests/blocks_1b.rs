//! blocks-1b: the compiler halves of blocks-1's engine asks
//! (`specs/blocks-1b.md`). Against Manifold's real host bundle; without an engine
//! it fails (`review_driver_support/engine.rs`).
//!
//! - E4: a block timer counted in ticks (`on every 20t`) is the engine's count of
//!   ticks (`TimerFormWire` 4 to 7); a count of ticks anywhere else is still P0902.
//! - E5: an interval that is a setting times or over a number (`grow_time / 2`,
//!   `stages * 20t`) follows the setting (8 to 11, `IntervalWire`); one that uses a
//!   setting another way is worked out when the mod loads, and the build says so
//!   (P0446). A timer of numbers in seconds is declared as before.
//! - E2: `Loot.roll(@table)` is a loop's list, whose turns each hand on a stack
//!   (P0706), and which can't stop early or wait while stacks are to come (P0726);
//!   or a local list of unique stacks (B7): looked at, taken out, looped over,
//!   passed on, never copied or left to vanish. Its run is in `blocks_backend.rs`.
//! - E3b: a block's `needs` keeps a component of the mod on its cell: the build
//!   writes the engine's declaration (`data/block_components/<part>.ron`), and a
//!   component that hears events, has settings, raises events, holds a type the
//!   cell can't or names `entity` is refused (P0456, P0465). Its run is in
//!   `blocks_backend.rs`.

mod review_backend_support;

use patina_host::Value;
use review_backend_support::*;

const SPROUT_DEF: &str = r#"Block(
    name: "game:sprout",
    properties: [(name: "stage", kind: Int(min: 0, max: 4), default: 0)],
)"#;

/// The corpus's assets, the sprout's definition and its loot table.
fn sprout_assets() -> patina_sema::Assets {
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read("sprout.block.ron", SPROUT_DEF).unwrap());
    a.add("loot_table", "game:sprout_pick");
    a
}

/// A sprout whose timers are each of `heads` (`every …`), with `members` before them.
fn sprout(members: &str, heads: &[&str]) -> String {
    let mut out = format!("block Sprout {{\n{members}");
    for h in heads {
        out.push_str(&format!("    on {h} {{\n        block.stage = 1\n    }}\n"));
    }
    out.push_str("}\n");
    out
}

/// A build of `src` with the sprout's definition and `build.state`.
fn built(src: &str) -> patina_db::Build {
    let Some(backend) = backend() else {
        panic!("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/")
    };
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    db.set_assets(sprout_assets());
    db.set_uses(vec!["build.state".into(), "item.give".into()]);
    db.set_file("scripts/sprout.pta", src.to_string());
    db.build(MOD, &Default::default())
}

/// A form as the engine reads it, in short: `ExactTicks(every=20)`.
fn short(v: &Value) -> String {
    match v {
        Value::Variant(name, None) => name.clone(),
        Value::Variant(name, Some(p)) => format!("{name}({})", short(p)),
        Value::Struct(fields) => fields
            .iter()
            .map(|(k, v)| format!("{k}={}", short(v)))
            .collect::<Vec<_>>()
            .join(","),
        Value::F32(x) => format!("{x}"),
        Value::Uint(n) => format!("{n}"),
        Value::Str(s) => s.clone(),
        other => format!("{other:?}"),
    }
}

/// Each declared block timer's form, in short.
fn forms(src: &str) -> Vec<String> {
    let backend = backend().unwrap();
    let linked = linked(built(src));
    let decls = declared(&backend, &linked);
    items(at(&decls, "script.block_timers"))
        .iter()
        .map(|t| short(at(t, "form")))
        .collect()
}

#[test]
fn a_block_timer_in_ticks_is_the_engines_count_of_ticks() {
    assert_eq!(
        forms(&sprout(
            "",
            &[
                "every 20t",
                "every ~200t",
                "every 20t, chance: 0.05",
                "every 20t..40t"
            ]
        )),
        [
            "ExactTicks(every=20)",
            "MemorylessTicks(mean=200)",
            "ChanceTicks(step=20,chance=0.05)",
            "RangeTicks(min=20,max=40)",
        ]
    );
}

#[test]
fn a_timer_of_seconds_is_declared_as_before() {
    assert_eq!(
        forms(&sprout(
            "",
            &["every 5s", "every 2s * 2 + 1s", "every 1min..2min"]
        )),
        [
            "Exact(every_secs=5)",
            "Exact(every_secs=5)",
            "Range(min_secs=60,max_secs=120)",
        ]
    );
}

#[test]
fn an_interval_of_a_setting_follows_it() {
    assert_eq!(
        forms(&sprout(
            "    let grow_time = 8min\n    let stages = 4\n",
            &[
                "every grow_time / 2",
                "every ~grow_time",
                "every stages * 20t",
                "every 1min..grow_time",
                "every 2 * grow_time, chance: 0.5",
            ]
        )),
        [
            "ExactIn(every=SettingSecs(name=grow_time,scale=0.5))",
            "MemorylessIn(mean=SettingSecs(name=grow_time,scale=1))",
            "ExactIn(every=SettingTicks(name=stages,scale=20))",
            "RangeIn(min=Secs(60),max=SettingSecs(name=grow_time,scale=1))",
            "ChanceIn(step=SettingSecs(name=grow_time,scale=2),chance=0.5)",
        ]
    );
}

#[test]
fn a_range_from_seconds_to_ticks_names_both() {
    assert_eq!(
        forms(&sprout("", &["every 1s..40t"])),
        ["RangeIn(min=Secs(1),max=Ticks(40))"]
    );
}

#[test]
fn a_setting_used_another_way_is_worked_out_at_load_and_said() {
    let src = sprout(
        "    let rate = 2/s\n    let grow_time = 8min\n",
        &["every 1 / rate", "every grow_time + 30s"],
    );
    let b = built(&src);
    let warned: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0446")
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(warned.len(), 2, "{:#?}", b.diagnostics);
    assert!(warned[0].contains("`rate`"), "{warned:?}");
    assert!(warned[1].contains("`grow_time`"), "{warned:?}");
    assert_eq!(
        forms(&src),
        ["Exact(every_secs=0.5)", "Exact(every_secs=510)"]
    );
}

#[test]
fn ticks_are_refused_outside_a_block_timer_and_when_not_whole() {
    let b = built(
        "component Trap {
    var armed = false

    on use(user: Player) {
        wait 20t
        armed = true
    }
}
",
    );
    assert_eq!(first_error(&b).0, "P0902");
    let b = built(&sprout("", &["every 0.5t"]));
    assert_eq!(first_error(&b).0, "P0475");
    let b = built(&sprout("", &["every 1s + 20t"]));
    assert_eq!(first_error(&b).0, "P0475");
}

/// A sprout whose `on placed` runs `body`.
fn placed(body: &str) -> String {
    format!("block Sprout {{\n    on placed(by: Player?) {{\n{body}    }}\n}}\n")
}

/// The codes of a build's errors (each said, should a test fail).
fn errors(src: &str) -> Vec<&'static str> {
    built(src)
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            d.code
        })
        .collect()
}

#[test]
fn a_roll_is_a_loops_list_whose_turns_each_hand_on_a_stack() {
    let ok = placed(
        "        for stack in Loot.roll(@game:sprout_pick) {
            if stack.count > 1 {
                world.drop(stack, at: block.position)
            } else {
                stack.burn(\"too few\")
            }
        }
",
    );
    assert_eq!(errors(&ok), Vec::<&str>::new());
    // A turn that hands nothing on.
    let lost = placed(
        "        for stack in Loot.roll(@game:sprout_pick) {
            if stack.count > 1 {
                world.drop(stack, at: block.position)
            }
        }
",
    );
    assert!(errors(&lost).contains(&"P0706"), "{:?}", errors(&lost));
    // Out early: the stacks still to come would vanish.
    for exit in ["break", "return", "wait 1s"] {
        let early = placed(&format!(
            "        for stack in Loot.roll(@game:sprout_pick) {{
            world.drop(stack, at: block.position)
            {exit}
        }}
"
        ));
        assert!(
            errors(&early).contains(&"P0726"),
            "{exit}: {:?}",
            errors(&early)
        );
    }
    // An inner loop's `break` is that loop's.
    let inner = placed(
        "        for stack in Loot.roll(@game:sprout_pick) {
            for n in [1, 2] {
                if n == 2 { break }
            }
            world.drop(stack, at: block.position)
        }
",
    );
    assert_eq!(errors(&inner), Vec::<&str>::new());
}

/// `let drops = Loot.roll(@table)` keeps the roll's stacks in a local list of unique
/// values [B7, A6]: a look at an item (`drops[0]`, `first`) reads it, `remove(at:)`
/// takes one out to hand on, a loop over the list hands each on in its turn, and
/// the list itself is passed, returned, never copied and never left to vanish.
#[test]
fn a_roll_kept_in_a_local_is_a_list_whose_stacks_are_each_handed_on() {
    // Kept, then looped over.
    let kept = placed(
        "        let drops = Loot.roll(@game:sprout_pick)
        for stack in drops {
            world.drop(stack, at: block.position)
        }
",
    );
    assert_eq!(errors(&kept), Vec::<&str>::new());
    // Looked at, one taken out, the rest looped over.
    let looked = placed(
        "        var drops = Loot.roll(@game:sprout_pick)
        if drops.count > 1 {
            print(\"{drops.count} stacks\")
        }
        if let top = drops[0] {
            print(\"{top.count} on top\")
        }
        if let first = drops.first {
            print(\"{first.count} first\")
        }
        if drops.any(s => s.count > 3) {
            print(\"a big one\")
        }
        let counts = drops.map(s => s.count)
        if let one = drops.remove(at: 0) {
            one.burn(\"the sprout keeps one\")
        }
        for stack in drops {
            world.drop(stack, at: block.position)
        }
",
    );
    assert_eq!(errors(&looked), Vec::<&str>::new());
    // A stack taken out and put back.
    let back = placed(
        "        var drops = Loot.roll(@game:sprout_pick)
        if let one = drops.remove(at: 0) {
            drops.add(one)
        }
        if let two = drops.remove(at: 0) {
            drops.insert(two, at: 0)
        }
        for stack in drops {
            world.drop(stack, at: block.position)
        }
",
    );
    assert_eq!(errors(&back), Vec::<&str>::new());
    // Passed on to a function that takes it, and given back by one.
    let passed = "block Sprout {
    fn scatter(drops: [ItemStack]) {
        for stack in drops {
            world.drop(stack, at: block.position)
        }
    }

    fn rolled() -> [ItemStack] {
        let drops = Loot.roll(@game:sprout_pick)
        return drops
    }

    on placed(by: Player?) {
        scatter(rolled())
        let more = Loot.roll(@game:sprout_pick)
        scatter(more)
    }
}
";
    assert_eq!(errors(passed), Vec::<&str>::new());
    // Never handed on: the list would vanish, with its stacks.
    let lost = placed(
        "        let drops = Loot.roll(@game:sprout_pick)
        print(\"{drops.count}\")
",
    );
    assert!(errors(&lost).contains(&"P0706"), "{:?}", errors(&lost));
    let unkept = placed("        Loot.roll(@game:sprout_pick)\n");
    assert!(errors(&unkept).contains(&"P0706"), "{:?}", errors(&unkept));
    // A function given the list that doesn't hand it on.
    let dropped = "block Sprout {
    fn count_of(drops: [ItemStack]) -> int {
        return drops.count
    }

    on placed(by: Player?) {
        let n = count_of(Loot.roll(@game:sprout_pick))
    }
}
";
    assert!(errors(dropped).contains(&"P0706"), "{:?}", errors(dropped));
    // Copied: the list is in one place at a time.
    let copied = placed(
        "        let drops = Loot.roll(@game:sprout_pick)
        let again = drops
        for stack in drops {
            world.drop(stack, at: block.position)
        }
        for stack in again {
            world.drop(stack, at: block.position)
        }
",
    );
    assert!(errors(&copied).contains(&"P0721"), "{:?}", errors(&copied));
    // Looped over twice: the first loop spent it.
    let twice = placed(
        "        let drops = Loot.roll(@game:sprout_pick)
        for stack in drops {
            world.drop(stack, at: block.position)
        }
        for stack in drops {
            world.drop(stack, at: block.position)
        }
",
    );
    assert!(errors(&twice).contains(&"P0721"), "{:?}", errors(&twice));
    // A look handed over: `remove(at:)` takes one out.
    for look in ["drops[0]", "drops.first", "drops.last"] {
        let handed = placed(&format!(
            "        let drops = Loot.roll(@game:sprout_pick)
        if let top = {look} {{
            world.drop(top, at: block.position)
        }}
        for stack in drops {{
            world.drop(stack, at: block.position)
        }}
"
        ));
        assert!(
            errors(&handed).contains(&"P0720"),
            "{look}: {:?}",
            errors(&handed)
        );
    }
    // Held across a wait, which ends the run.
    let waited = placed(
        "        let drops = Loot.roll(@game:sprout_pick)
        wait 1s
        for stack in drops {
            world.drop(stack, at: block.position)
        }
",
    );
    assert!(errors(&waited).contains(&"P0724"), "{:?}", errors(&waited));
    // A loop over the kept list stops early or waits: the stacks still to come
    // would vanish.
    for exit in ["break", "return", "wait 1s"] {
        let early = placed(&format!(
            "        let drops = Loot.roll(@game:sprout_pick)
        for stack in drops {{
            world.drop(stack, at: block.position)
            {exit}
        }}
"
        ));
        assert!(
            errors(&early).contains(&"P0726"),
            "{exit}: {:?}",
            errors(&early)
        );
    }
    // A turn that hands nothing on.
    let turn = placed(
        "        let drops = Loot.roll(@game:sprout_pick)
        for stack in drops {
            print(\"{stack.count}\")
        }
",
    );
    assert!(errors(&turn).contains(&"P0706"), "{:?}", errors(&turn));
    // A new list of the same stacks would copy them.
    for copy in [
        "drops.filter(s => s.count > 1)",
        "drops.sort_by(s => s.count)",
    ] {
        let made = placed(&format!(
            "        let drops = Loot.roll(@game:sprout_pick)
        let some = {copy}
        for stack in drops {{
            world.drop(stack, at: block.position)
        }}
"
        ));
        assert!(
            errors(&made).contains(&"P0906"),
            "{copy}: {:?}",
            errors(&made)
        );
    }
    // A stack put where one is: the one there would vanish.
    let replaced = placed(
        "        var drops = Loot.roll(@game:sprout_pick)
        if let one = drops.remove(at: 0) {
            drops[0] = one
        }
        for stack in drops {
            world.drop(stack, at: block.position)
        }
",
    );
    assert!(
        errors(&replaced).contains(&"P0706"),
        "{:?}",
        errors(&replaced)
    );
}

/// A roll made and only read, `Loot.roll(@t).count`: no one is given its stacks, so
/// the build says they vanish (P0706), where the roll is made and naming what is
/// read, rather than leaving it to the engine's backstop when the run ends holding
/// them. Read inside text or through `first`, the same; kept with `let`, read and
/// handed on, nothing is said.
#[test]
fn a_roll_only_read_through_a_property_vanishes_where_it_is_made() {
    const ROLL: &str = "Loot.roll(@game:sprout_pick)";
    for (body, read) in [
        (
            format!(
                "        let n = {ROLL}.count
        print(\"{{n}}\")
"
            ),
            "count",
        ),
        (
            format!(
                "        print(\"{{{ROLL}.count}} stacks\")
"
            ),
            "count",
        ),
        (
            format!(
                "        if let one = {ROLL}.first {{
            print(\"{{one.count}}\")
        }}
"
            ),
            "first",
        ),
    ] {
        let src = placed(&body);
        let b = built(&src);
        let vanished: Vec<_> = b.diagnostics.iter().filter(|d| d.code == "P0706").collect();
        assert_eq!(vanished.len(), 1, "{body}: {:?}", b.diagnostics);
        let d = vanished[0];
        assert_eq!(
            d.message,
            format!(
                "`{ROLL}` would vanish here: only its `{read}` is read, and it's never given to anyone."
            ),
            "{body}"
        );
        let at = src.find(ROLL).unwrap() as u32;
        assert_eq!(
            (d.range.start, d.range.end),
            (at, at + ROLL.len() as u32),
            "{body}"
        );
    }
    // Kept, read, and handed on.
    let kept = placed(&format!(
        "        let drops = {ROLL}
        print(\"{{drops.count}} stacks\")
        for stack in drops {{
            world.drop(stack, at: block.position)
        }}
"
    ));
    assert_eq!(errors(&kept), Vec::<&str>::new());
}

/// A sprout that needs `Jar`, and the jar `jar` (its members).
fn needing(jar: &str, sprout: &str) -> String {
    format!("component Jar {{\n{jar}}}\n\nblock Sprout {{\n    needs jar: Jar\n{sprout}}}\n")
}

#[test]
fn a_component_a_block_needs_is_declared_on_its_cells() {
    let src = needing(
        "    sync var count = 0\n    sync var names: [string] = []\n\n    pub fn add() {\n        count += 1\n    }\n",
        "    on placed(by: Player?) {\n        jar.add()\n    }\n",
    );
    let b = built(&src);
    let linked = linked(b);
    let (path, text) = linked
        .data_files
        .iter()
        .find(|(p, _)| p.starts_with("data/block_components/"))
        .expect("the jar's declaration");
    assert_eq!(path, "data/block_components/jar--public.ron");
    for want in [
        "id: \"game:jar--public\"",
        "codec: Dynamic",
        "(name: \"count\", kind: I64)",
        "(name: \"names\", kind: List(String))",
        "replicate: ToAll",
        "applies_to: \"game:sprout\"",
        "max_bytes: 65536",
    ] {
        assert!(text.contains(want), "{want} in {text}");
    }
}

#[test]
fn a_component_kept_on_a_cell_runs_only_when_its_block_calls_it() {
    let ok = needing(
        "    var count = 0\n\n    pub fn add() {\n        count += 1\n    }\n",
        "    on placed(by: Player?) {\n        jar.add()\n    }\n",
    );
    assert_eq!(errors(&ok), Vec::<&str>::new());
    for (jar, why) in [
        (
            "    var count = 0\n    on every 1s {\n        count += 1\n    }\n",
            "hears",
        ),
        ("    let size = 3\n", "setting"),
        ("    var best: int? = none\n", "type a block's cell"),
        ("    var a = 0\n    sync var b = 0\n", "one audience"),
        ("    event filled()\n", "raises"),
    ] {
        let b = built(&needing(jar, ""));
        let said: Vec<String> = b
            .diagnostics
            .iter()
            .filter(|d| d.code == "P0456")
            .map(|d| d.message.clone())
            .collect();
        assert!(
            said.iter().any(|m| m.contains(why)),
            "{why}: {:#?}",
            b.diagnostics
        );
    }
    // Its code has no entity.
    let entity = needing(
        "    var count = 0\n\n    pub fn add() {\n        count = entity.players.count\n    }\n",
        "",
    );
    assert!(errors(&entity).contains(&"P0465"), "{:?}", errors(&entity));
}

/// A jar that keeps a count, coins and a map of stacks, needed by the sprout, with
/// `jar`'s other members `extra` [B3].
fn holding(extra: &str) -> String {
    format!(
        "pub amount Coins\n\n{}",
        needing(
            &format!(
                "    var count = 0\n    var coins: Coins = Coins.zero\n    var stacks: [int: ItemStack] = [:]\n{extra}\n    pub fn fill() {{\n        coins.merge(Coins.mint(3, reason: \"jar\"))\n        stacks[count] = ItemStack.mint(@game:petal, count: 2, reason: \"jar\")\n        count += 1\n    }}\n"
            ),
            "    on placed(by: Player?) {\n        jar.fill()\n    }\n",
        )
    )
}

/// The build of `src` with a petal to mint.
fn built_with_petal(
    src: &str,
    backend: std::sync::Arc<patina_manifold::Backend>,
) -> patina_db::Build {
    let mut db = patina_db::Db::new(backend);
    let mut assets = sprout_assets();
    assets.add("item", "game:petal");
    db.set_assets(assets);
    db.set_uses(vec!["build.state".into(), "item.give".into()]);
    db.set_file("scripts/sprout.pta", src.to_string());
    db.build(MOD, &Default::default())
}

/// B3: coins and a map of items or coins in a component a block needs are kept in
/// the engine's item cells on the block. The cell's record keeps the rest, the
/// maps' rows last as one opaque field; the coins are not in it. The component's
/// cell ops are the block forms, and its record has codecs of its own.
#[test]
fn items_and_coins_a_block_needs_are_kept_in_its_cells() {
    let backend = backend().expect("an engine checkout");
    let b = built_with_petal(&holding(""), backend);
    let linked = linked(b);
    let (path, text) = linked
        .data_files
        .iter()
        .find(|(p, _)| p.starts_with("data/block_components/"))
        .expect("the jar's declaration");
    assert_eq!(path, "data/block_components/jar.ron");
    let count = text.find("(name: \"count\", kind: I64)").expect(text);
    let rows = text.find("(name: \"stacks\", kind: Opaque)").expect(text);
    assert!(count < rows, "the rows last: {text}");
    assert!(
        !text.contains("\"coins\""),
        "no coins in the record: {text}"
    );
    let names: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    for want in [
        "patina.amount.block.put",
        "patina.amount.block.put_at",
        "patina.part.decode.game:jar#block",
        "patina.part.encode.game:jar#block",
    ] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
}

/// B3: the undo choice. A cell component that keeps only values is brought back by
/// an editor's revert (`undo: Include`, the engine's default, written out); one that
/// keeps items or coins is not (`undo: Exclude`), as the engine keeps its item cells
/// and every container's contents out of undo.
#[test]
fn a_cell_component_holding_items_is_kept_out_of_undo() {
    let undo_of = |linked: &patina_manifold::Linked| {
        let (_, text) = linked
            .data_files
            .iter()
            .find(|(p, _)| p.starts_with("data/block_components/"))
            .expect("the jar's declaration");
        let at = text.find("undo: ").expect(text);
        text[at..].lines().next().unwrap().to_string()
    };
    let values = linked(built(&needing(
        "    sync var count = 0\n\n    pub fn add() {\n        count += 1\n    }\n",
        "    on placed(by: Player?) {\n        jar.add()\n    }\n",
    )));
    assert_eq!(undo_of(&values), "undo: Include,");
    let backend = backend().expect("an engine checkout");
    let items = linked(built_with_petal(&holding(""), backend));
    assert_eq!(undo_of(&items), "undo: Exclude,");
}

/// B3: a component a block needs that keeps only coins has no record on the cell,
/// so no declaration; a `sync var` of coins and a map of plain values are refused
/// (P0456); and an engine without block cells keeps none (a build error).
#[test]
fn coins_alone_have_no_record_and_what_a_cell_cant_keep_is_refused() {
    let backend = backend().expect("an engine checkout");
    let coins = format!(
        "pub amount Coins\n\n{}",
        needing(
            "    var coins: Coins = Coins.zero\n\n    pub fn fill() {\n        coins.merge(Coins.mint(3, reason: \"jar\"))\n    }\n",
            "    on placed(by: Player?) {\n        jar.fill()\n    }\n",
        )
    );
    let linked = linked(built_with_petal(&coins, backend.clone()));
    assert!(
        !linked
            .data_files
            .iter()
            .any(|(p, _)| p.starts_with("data/block_components/")),
        "no record"
    );
    for (jar, why) in [
        (
            "    sync var coins: Coins = Coins.zero\n",
            "players' machines are not sent",
        ),
        ("    var seen: [int: int] = [:]\n", "type a block's cell"),
    ] {
        let src = format!("pub amount Coins\n\n{}", needing(jar, ""));
        let b = built_with_petal(&src, backend.clone());
        assert!(
            b.diagnostics
                .iter()
                .any(|d| d.code == "P0456" && d.message.contains(why)),
            "{why}: {:#?}",
            b.diagnostics
        );
    }
    let older = without(&["block_cells"]).expect("an engine checkout");
    let b = built_with_petal(&holding(""), older);
    assert!(
        b.diagnostics
            .iter()
            .any(|d| d.is_error() && d.message.contains("block_cells")),
        "{:#?}",
        b.diagnostics
    );
}
