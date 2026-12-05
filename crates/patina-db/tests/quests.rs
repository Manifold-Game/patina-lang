//! Rung 13's bytes (`specs/rung-13.md`, section 4): what the first and a further use
//! of each new thing adds to a shipped mod (a component without its names). Printed
//! as a table for the report, and held to the gates ([`GATES`], [`DATA_GATES`]).
//! A trait field's switch and a request carrying a record are measured against a
//! mod that reads its data already, so the `data-kinds` import is in both. A data
//! kind's read itself goes through host.json's `Data` members (E1, engine
//! `243a56ed20`). The questbook's mod is measured as the end-to-end tests build it.

mod review_sema_support;

use review_sema_support::*;

const TYPES: &str = "pub struct Pair {
    a: int
    b: int
}

enum Seen { picked(kind: int, amount: int), killed(victim: int), other }

// A party's component: its key names the team kind (`game:party`).
component Party {
    var founded = 0
}

// A realm's stream.
component Happenings {
    pub event happened(player: Player, amount: int)
    pub event reported(player: Player, key: string)
    pub fn report(player: Player, amount: int) { emit happened(player, amount: amount) }
    pub fn note(player: Player, key: string) { emit reported(player, key: key) }
}

component Book {
    var count = 0
    pub fn bump() { count += 1 }
}
";

/// A component with `members` of its own, whose `use` runs `body`.
fn probe(members: &str, body: &str) -> String {
    format!(
        "{TYPES}component Probe {{\n    var n = 0\n{members}    on use(by: Player) {{\n        n += 1\n{body}    }}\n}}\n"
    )
}

/// A built mod's bytes: shipped (without the two names sections), and in all.
fn bytes(files: &[(&str, &str)]) -> Option<(i64, i64)> {
    use wasmparser::{Parser, Payload};
    let o = build(files)?;
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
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
    let all = linked.component.len();
    Some(((all - names) as i64, all as i64))
}

fn shipped(members: &str, body: &str) -> i64 {
    bytes(&[("scripts/p.pta", &probe(members, body))])
        .expect("an engine")
        .0
}

const SEEN_FN: &str = "    fn seen(k: int) -> Seen {
        if k == 0 { return .picked(k, amount: 2) }
        return .other
    }
";

/// The gates (measured + 10%, rounded down): each thing's first use and a
/// further one, in bytes of a shipped mod, at most. Beside each, what it measured
/// when the gates were asserted (engine `9f274b2086`, at release).
const GATES: &[(&str, i64, i64)] = &[
    // 27 / 8: from perf-opt-1 the match without a guard folds further than the
    // second guard's (39 / 4 before; every build smaller).
    ("a `where` guard", 42, 9),
    // 65 / 62
    ("an optional setting", 71, 68),
    // 472 / 444
    ("a realm event handler", 519, 488),
    // 1,509 / 169. r8/run-actor (B6, the owner's Q34, 2026-12-05): 1,718 / 169: a
    // call through the engine's calls carries the run's player (`calls.carry-player`)
    // and the mod keeps that player for its runs (`player-of` in the use's run); re-gated
    // at the measure and a tenth.
    ("`realm.report` and its raise", 1_889, 185),
    // 859 / 110
    ("`Holder` and `player.team`", 944, 121),
    // 2,450 / 1,708: from perf-opt-1 a map of 8 rows or more is found through an
    // index; the first string-keyed map brings the index of string keys and the
    // hash of a string's bytes, 720 bytes (1,761 / 1,726 before).
    ("a string-keyed map (beside an int-keyed one)", 2_695, 1_898),
    // 425 / 411
    ("a local list built and returned", 467, 452),
    // 1,502 / 107
    // defects-c, 2026-11-19: a count the engine refuses fails the run in its words
    // (D50), which the first count pays for with the function that says an
    // `item-error` (1,920 measured; 1,652 before). Held to a tenth over it.
    ("`Inventory.count`", 2_112, 117),
    // 1,731 / 73
    ("`mint_stack` and `receive`", 1_904, 80),
];

#[test]
fn what_each_new_thing_costs_in_bytes() {
    if build(&[("scripts/p.pta", &probe("", ""))]).is_none() {
        return;
    }
    let bare = shipped("", "");
    let mut rows: Vec<(&str, i64, i64)> = Vec::new();

    // A `where` guard, against the same match without one; a second guard.
    let plain = shipped(
        SEEN_FN,
        "        n += match seen(n) {\n            .picked(k, a) => a\n            else => 0\n        }\n",
    );
    let guarded = shipped(
        SEEN_FN,
        "        n += match seen(n) {\n            .picked(k, a) where k == 3 => a\n            else => 0\n        }\n",
    );
    let guarded_two = shipped(
        SEEN_FN,
        "        n += match seen(n) {\n            .picked(k, a) where k == 3 => a\n            .killed(v) where v == 4 => 1\n            else => 0\n        }\n",
    );
    let plain_two = shipped(
        SEEN_FN,
        "        n += match seen(n) {\n            .picked(k, a) where k == 3 => a\n            .killed(v) => 1\n            else => 0\n        }\n",
    );
    rows.push(("a `where` guard", guarded - plain, guarded_two - plain_two));

    // An optional setting read, against a plain one; a second.
    let one_plain = shipped("    let cap: int = 3\n", "        n += cap\n");
    let one_opt = shipped(
        "    let cap: int? = 3\n",
        "        if let c = cap { n += c }\n",
    );
    let two_opt = shipped(
        "    let cap: int? = 3\n    let floor: int? = none\n",
        "        if let c = cap { n += c }\n        if let f = floor { n -= f }\n",
    );
    let two_mixed = shipped(
        "    let cap: int? = 3\n    let floor: int = 0\n",
        "        if let c = cap { n += c }\n        n -= floor\n",
    );
    rows.push((
        "an optional setting",
        one_opt - one_plain,
        two_opt - two_mixed,
    ));

    // A realm event handler (the stream's events are declared already); a second.
    let heard = shipped(
        "    on realm.happened(player: Player, amount: int) { n += amount }\n",
        "",
    );
    let heard_two = shipped(
        "    on realm.happened(player: Player, amount: int) { n += amount }\n    on realm.reported(player: Player, key: string) { n += 1 }\n",
        "",
    );
    rows.push(("a realm event handler", heard - bare, heard_two - heard));

    // A report to the player's realm (its carrier found, the raise there); a
    // second, of the other event.
    let reported = shipped("", "        by.realm.Happenings.report(by, amount: 2)\n");
    let reported_two = shipped(
        "",
        "        by.realm.Happenings.report(by, amount: 2)\n        by.realm.Happenings.note(by, key: \"x\")\n",
    );
    rows.push((
        "`realm.report` and its raise",
        reported - bare,
        reported_two - reported,
    ));

    // A holder: the player's party when they have one, else the player; the call
    // on it against the same call on the player alone. A further `team(…)`.
    let holder = "    fn holder(p: Player) -> Holder {\n        if let t = p.team(Party) { return t }\n        return p\n    }\n";
    let alone = "    fn holder(p: Player) -> Holder {\n        return p\n    }\n";
    let held = shipped(holder, "        holder(by).Book.bump()\n");
    let unheld = shipped(alone, "        holder(by).Book.bump()\n");
    let held_two = shipped(
        holder,
        "        holder(by).Book.bump()\n        if let t = by.team(Party) { n += 1 }\n",
    );
    rows.push(("`Holder` and `player.team`", held - unheld, held_two - held));

    // A string-keyed map beside an int-keyed one with the same operations; a
    // second string-keyed map.
    let ints = "    var ints: [int: int] = [:]\n";
    let int_ops = "        ints[n] = 1\n        n += ints[2] ?? 0\n        if let x = ints.remove(3) { n += x }\n        for k, v in ints { n += k + v }\n";
    let texts = "    var texts: [string: int] = [:]\n";
    let text_ops = "        texts[\"a/{n}\"] = 1\n        n += texts[\"b\"] ?? 0\n        if let x = texts.remove(\"c\") { n += x }\n        for k, v in texts { n += v }\n";
    let texts_two = "    var more: [string: int] = [:]\n";
    let text_ops_two = "        more[\"a/{n}\"] = 1\n        n += more[\"b\"] ?? 0\n        if let x = more.remove(\"c\") { n += x }\n        for k, v in more { n += v }\n";
    let int_map = shipped(ints, int_ops);
    let with_text = shipped(&format!("{ints}{texts}"), &format!("{int_ops}{text_ops}"));
    let with_two = shipped(
        &format!("{ints}{texts}{texts_two}"),
        &format!("{int_ops}{text_ops}{text_ops_two}"),
    );
    rows.push((
        "a string-keyed map (beside an int-keyed one)",
        with_text - int_map,
        with_two - with_text,
    ));

    // A local list built and returned, and looped over; a second.
    let builds = "    fn evens(k: int) -> [Pair] {\n        var out: [Pair] = []\n        var i = 0\n        while i < k {\n            out.add(Pair(a: i, b: k))\n            i += 2\n        }\n        return out\n    }\n";
    let builds_two = "    fn odds(k: int) -> [Pair] {\n        var out: [Pair] = []\n        var i = 1\n        while i < k {\n            out.add(Pair(a: i, b: k))\n            i += 2\n        }\n        return out\n    }\n";
    let listed = shipped(builds, "        for p in evens(n) { n += p.a }\n");
    let listed_two = shipped(
        &format!("{builds}{builds_two}"),
        "        for p in evens(n) { n += p.a }\n        for p in odds(n) { n += p.b }\n",
    );
    rows.push((
        "a local list built and returned",
        listed - bare,
        listed_two - listed,
    ));

    // `Inventory.count`; a second count, of another kind.
    let counted = shipped("", "        n += by.inventory.count(@base:bread)\n");
    let counted_two = shipped(
        "",
        "        n += by.inventory.count(@base:bread)\n        n += by.inventory.count(@base:wheat_seeds)\n",
    );
    rows.push(("`Inventory.count`", counted - bare, counted_two - counted));

    // A stack minted with a reason and received by the player; a second.
    let given = shipped(
        "",
        "        by.receive(ItemStack.mint(@base:bread, count: 2, reason: \"probe\"))\n",
    );
    let given_two = shipped(
        "",
        "        by.receive(ItemStack.mint(@base:bread, count: 2, reason: \"probe\"))\n        by.receive(ItemStack.mint(@base:wheat_seeds, count: 1, reason: \"probe\"))\n",
    );
    rows.push((
        "`mint_stack` and `receive`",
        given - bare,
        given_two - given,
    ));

    eprintln!("== rung 13: what each new thing adds to a shipped mod, in bytes ==");
    eprintln!("| What | First use | A further one |");
    eprintln!("|---|---|---|");
    for (what, first, further) in &rows {
        eprintln!("| {what} | {first} | {further} |");
    }
    // Each held to its gate; every one over it named at once.
    let mut over = Vec::new();
    for (what, first, further) in &rows {
        let Some((_, gate, gate_further)) = GATES.iter().find(|(name, ..)| name == what) else {
            over.push(format!("{what} has no gate"));
            continue;
        };
        if first > gate {
            over.push(format!("{what}: {first} over its gate of {gate}"));
        }
        if further > gate_further {
            over.push(format!(
                "{what}, a further one: {further} over its gate of {gate_further}"
            ));
        }
    }
    assert!(over.is_empty(), "over the gates: {over:#?}");
}

/// A kind of data whose tasks offer a trait: `Collect`, and with `two` a second
/// struct offering it (`Kill`, which leaves `goal` to the trait's default).
fn data_types(two: bool) -> String {
    let kill = if two {
        "pub struct Kill: QuestTask {\n    count: int = 1\n}\n"
    } else {
        ""
    };
    format!(
        "pub data Chapter in \"quests/\"

pub struct Chapter {{
    id: string
    quests: [Quest]
}}

pub struct Quest {{
    id: string
    tasks: [TaskEntry]
}}

pub struct TaskEntry {{
    id: string
    kind: QuestTask
}}

pub trait QuestTask {{
    fn goal() -> int => 1
}}

pub struct Collect: QuestTask {{
    count: int = 1
    fn goal() -> int => count
}}
{kill}"
    )
}

/// The data-reading probe: `members`, and a `use` that reads every task of every
/// chapter, doing `each` with `t` for each.
fn data_probe(two: bool, members: &str, each: &str) -> i64 {
    let src = format!(
        "{}component Probe {{\n    var n = 0\n{members}    on use(by: Player) {{\n        for c in data.all(Chapter) {{\n            for q in c.quests {{\n                for t in q.tasks {{\n                    n += 1\n{each}                }}\n            }}\n        }}\n    }}\n}}\n",
        data_types(two)
    );
    bytes(&[("scripts/p.pta", &src)]).expect("an engine").0
}

/// [`data_probe`] with a struct more in the kind's tree: each quest's place.
fn data_probe_with_place() -> i64 {
    let types = data_types(false).replace(
        "pub struct Quest {\n    id: string\n    tasks: [TaskEntry]\n}",
        "pub struct MapAt {\n    x: int\n    y: int\n}\n\npub struct Quest {\n    id: string\n    at: MapAt\n    tasks: [TaskEntry]\n}",
    );
    let src = format!(
        "{types}component Probe {{\n    var n = 0\n    on use(by: Player) {{\n        for c in data.all(Chapter) {{\n            for q in c.quests {{\n                n += q.at.x\n                for t in q.tasks {{\n                    n += 1\n                }}\n            }}\n        }}\n    }}\n}}\n"
    );
    bytes(&[("scripts/p.pta", &src)]).expect("an engine").0
}

/// The gates of the rows measured against a mod that reads its data (measured +
/// 10%, rounded down), with what each measured beside it.
const DATA_GATES: &[(&str, i64, i64)] = &[
    // 279 / 108. perf/trait-values-in-data (2026-11-21): 301 / 111 → 258 / 34: a call
    // through a trait value works out its struct once (`patina.data.offer.<trait>`,
    // shared) and branches on its place, where each call site carried the name compare
    // and the decode for every struct offering the trait; re-gated at the measure and
    // a tenth.
    // trait-remainders (337, Q2; engine E19 `data_delimited`, 2026-11-22): 258 → 1,173: a
    // mod whose `pub` kind takes its own `pub` trait is a library a dependent can fill, so
    // its call through the trait falls back to the host for a struct keyed by another
    // mod's namespace (`patina.data.call_struct.<trait>.<fn>` and `calls.call-struct`'s
    // import and reply, shared per trait function, not per call site); re-gated at the
    // measure and a tenth.
    // questbook-rest (batch V, 2026-11-22): 1,173 / 34 → 1,210 / 45: the call through
    // `calls.call-struct` is declared (`CallRef::Method`), so the engine stages what a
    // dependent's struct writes (a game's reward given by base's questbook). The code is
    // unchanged; the declarations grow by the method ref in each system's calls and in
    // each offered function's that runs the mod's code (37 bytes), and a further struct
    // offering the trait is a further offered function carrying it (11 bytes). The
    // further one re-gated at the measure and a tenth.
    // r8/run-actor (B6, the owner's Q34, 2026-12-05): 1,789: a call through a `pub`
    // trait may reach another mod, so it carries the run's player, and the mod keeps
    // that player for its runs; re-gated at the measure and a tenth.
    (
        "a trait field's switch (a further case: a struct offering it)",
        1967,
        49,
    ),
    // 779
    (
        "a request with a record by id and an optional (more than one with a string)",
        856,
        0,
    ),
    // 1,581 / 234 (engine 243a56ed20). perf/cost-items (2026-11-21): 1,890 / 219: a
    // mod that reads one kind of data keeps its decoded entries between runs while
    // the kind's revision holds (criterion 4's C06), 413 bytes more at the first read
    // (the revision asked and compared, the kept region recorded, and the allocator
    // that goes around it); re-gated at the measure and a tenth.
    // perf/trait-values-in-data (2026-11-21): 1,890 → 2,035 / 219, within the gate: a
    // kept kind whose entries hold trait values decodes them with the entries (each
    // through `patina.data.offer.<trait>` and its structs' decoders, 145 bytes), so a
    // call through one decodes nothing.
    // trait-remainders (337, Q2; E19, 2026-11-22): 2,035 → 2,121: the decoder keeps
    // another mod's struct in a trait field, keyed by its namespace and delimited, as
    // bytes for the host call; re-gated at the measure and a tenth.
    (
        "a data kind read (`Data.entries` and its decoder; a further struct)",
        2_333,
        257,
    ),
];

#[test]
fn what_reading_data_adds_in_bytes() {
    if build(&[("scripts/p.pta", &probe("", ""))]).is_none() {
        return;
    }
    let mut rows: Vec<(&str, i64, i64)> = Vec::new();

    // A call through the trait on a task's kind; a second struct offering it.
    let read = data_probe(false, "", "");
    let switched = data_probe(false, "", "                    n += t.kind.goal()\n");
    let read_two = data_probe(true, "", "");
    let switched_two = data_probe(true, "", "                    n += t.kind.goal()\n");
    rows.push((
        "a trait field's switch (a further case: a struct offering it)",
        switched - read,
        (switched_two - read_two) - (switched - read),
    ));

    // A request carrying a quest by its id, an optional and a default, against
    // one carrying a string.
    let plain = data_probe(
        false,
        "    on request claim(player: Player, quest: string) { n += 1 }\n",
        "",
    );
    let record = data_probe(
        false,
        "    on request claim(player: Player, quest: Quest, choice: int? = none) { n += 1 }\n",
        "",
    );
    rows.push((
        "a request with a record by id and an optional (more than one with a string)",
        record - plain,
        0,
    ));

    // A kind's read itself (`Data.entries` and the kind's decoder), against the
    // same mod reading nothing; a further struct in the kind's tree (a quest's
    // place on the map), read the same way.
    let unread = {
        let src = format!(
            "{}component Probe {{\n    var n = 0\n    on use(by: Player) {{\n        n += 1\n    }}\n}}\n",
            data_types(false)
        );
        bytes(&[("scripts/p.pta", &src)]).expect("an engine").0
    };
    rows.push((
        "a data kind read (`Data.entries` and its decoder; a further struct)",
        read - unread,
        data_probe_with_place() - read,
    ));

    eprintln!("== rung 13: against a mod that reads its data, in bytes ==");
    eprintln!("| What | First use | A further one |");
    eprintln!("|---|---|---|");
    for (what, first, further) in &rows {
        eprintln!("| {what} | {first} | {further} |");
    }
    let mut over = Vec::new();
    for (what, first, further) in &rows {
        let Some((_, gate, gate_further)) = DATA_GATES.iter().find(|(name, ..)| name == what)
        else {
            over.push(format!("{what} has no gate"));
            continue;
        };
        if first > gate {
            over.push(format!("{what}: {first} over its gate of {gate}"));
        }
        if further > gate_further {
            over.push(format!(
                "{what}, a further one: {further} over its gate of {gate_further}"
            ));
        }
    }
    assert!(over.is_empty(), "over the gates: {over:#?}");
}

/// The questbook's mod as the end-to-end tests assemble it
/// (`tests/mods/patina-quests`): the example's scripts with the test mod's own task
/// kind (`Report`), its data and the example's chapter, on the base packs it names
/// (base-quests' `Happenings`, base-teams' `Party`, base-items' `CoinPurse`;
/// ladder-on-base 2). Shipped (without the names sections), against the spec's
/// 45,000 to 70,000 and the magpie's 35,948.
#[test]
fn what_the_questbooks_mod_ships() {
    let Some(backend) = backend() else { return };
    let (mut a, surfaces) = on_base(&["base-quests", "base-teams", "base-items"]);
    let mut db = patina_db::Db::new(backend);
    // Every player carries the purse and the book (the player pack's patch).
    a.add("player_component", "base:coin_purse");
    a.add("player_component", "game:quest_progress");
    // The mod's own data: its entries are assets its scripts and chapters name (the
    // tag `game:visits` a `Report` task counts), as the driver reads them.
    let root = root();
    let data = root.join("tests/mods/patina-quests/data");
    let mut files = Vec::new();
    let mut stack = vec![data.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "ron") {
                let rel = p
                    .strip_prefix(&data)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&p).unwrap();
                patina_manifold::assets::add_data_file(&mut a, &format!("data/{rel}"), &text);
                files.push((rel, text));
            }
        }
    }
    db.set_assets(a);
    db.set_uses(
        ["item.give", "container.access"]
            .iter()
            .map(|u| u.to_string())
            .collect(),
    );
    db.set_interfaces(surfaces);
    let mut scripts = Vec::new();
    for dir in [
        "examples/scripts/11-questbook",
        "tests/mods/patina-quests/scripts",
    ] {
        for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "pta") {
                scripts.push(p);
            }
        }
    }
    for p in &scripts {
        let name = p.file_name().unwrap().to_string_lossy();
        db.set_file(
            &format!("scripts/{name}"),
            std::fs::read_to_string(p).unwrap(),
        );
    }
    for (rel, text) in files {
        db.set_data(&rel, text);
    }
    db.set_data(
        "quests/harvest.ron",
        read("examples/scripts/11-questbook/harvest.quest.ron"),
    );
    let b = db.build("game", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the questbook builds: {errors:#?}");
    let linked = b.linked.as_ref().expect("it links");
    let shipped = shipped_of(linked);
    eprintln!(
        "bytes: the questbook's mod, shipped: {shipped} ({} in all; {} scripts)",
        linked.component.len(),
        scripts.len()
    );
    assert!(
        shipped <= QUESTBOOK_GATE,
        "{shipped} B is over its gate of {QUESTBOOK_GATE}"
    );
}

/// The questbook's mod's gate, shipped bytes (measured + 10%, rounded down).
/// Measured 71,676 (85,328 in all), 2026-11-17, engine `bd77444565`.
/// trait-remainders (337, Q2; engine E19 `data_delimited`, 2026-11-22): 78,534 → 85,857
/// (100,892 in all): its `pub` structs offered for its own `pub` traits its kinds take,
/// so a dependent's own kind can hold and call them (`Collect`, `Kill`, `Items`, `Coins`;
/// 5,251), and its trait calls' fallback for a dependent's struct its data holds
/// (`calls.call-struct`, 1,906); re-gated at the measure and a tenth.
const QUESTBOOK_GATE: i64 = 94_442;

/// A linked mod's shipped bytes: without the two names sections.
fn shipped_of(linked: &patina_manifold::Linked) -> i64 {
    use wasmparser::{Parser, Payload};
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
