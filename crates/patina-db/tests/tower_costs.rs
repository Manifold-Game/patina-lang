//! Rung 9's bytes: what the first and the second use of each new thing adds to a
//! shipped mod (a component without its names), and what the example's mod is.
//! Printed as a table for the report (`docs/slice-9-report.md`); the budgets are the
//! orchestrator's to set from it.
//!
//! "Nothing unused costs a byte" is asserted where the nova, the belt and the
//! grapple are built (`freeze_backend.rs`, `grapple.rs`).

mod review_sema_support;

use patina_manifold::ManifoldLinked;
use review_sema_support::*;

const WORLD: &str = "component Health {
    let max = 10
    sync var current = 10
    pub fn hurt(amount: int) {
        current -= amount
    }
}
component Enemy {
    needs health: Health
    sync var marks = 0
    pub fn mark() {
        marks += 1
    }
}
";

/// A component with `settings` and `members` of its own, whose use runs `body`.
fn probe(settings: &str, members: &str, body: &str) -> String {
    format!(
        "{WORLD}component Probe {{\n    sync var n = 0\n{settings}{members}    on use(by: Player) {{\n        n += 1\n{body}    }}\n}}\n"
    )
}

/// A built mod's bytes: shipped (without the two names sections), in all, and its
/// core module's without its names.
fn bytes(files: &[(&str, &str)]) -> Option<(i64, i64, i64)> {
    Some(bytes_of(build(files)?))
}

/// [`bytes`] of a built mod.
fn bytes_of(o: Out) -> (i64, i64, i64) {
    use wasmparser::{Parser, Payload};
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
    let core = (linked.core.len() - names) as i64;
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
    ((all - names) as i64, all as i64, core)
}

/// A built mod by what its bytes are: each function of the core module by name,
/// and the module's other sections.
fn parts(text: &str) -> Option<std::collections::BTreeMap<String, i64>> {
    use wasmparser::{KnownCustom, Name, Parser, Payload};
    let o = build(&[("scripts/p.pta", text)])?;
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
    let mut out = std::collections::BTreeMap::new();
    let (mut imported, mut bodies, mut names) =
        (0u32, Vec::new(), std::collections::BTreeMap::new());
    for p in Parser::new(0).parse_all(&linked.core) {
        let mut section = |name: &str, n: usize| {
            *out.entry(format!("[{name}]")).or_insert(0) += n as i64;
        };
        match p.unwrap() {
            Payload::ImportSection(r) => {
                section("imports", r.range().len());
                for i in r.into_imports() {
                    if matches!(i.unwrap().ty, wasmparser::TypeRef::Func(_)) {
                        imported += 1;
                    }
                }
            }
            Payload::TypeSection(r) => section("types", r.range().len()),
            Payload::FunctionSection(r) => section("function table", r.range().len()),
            Payload::ExportSection(r) => section("exports", r.range().len()),
            Payload::GlobalSection(r) => section("globals", r.range().len()),
            Payload::DataSection(r) => {
                let all = r.range().len();
                let declarations = linked.manifold().declarations.len().min(all);
                section("declarations", declarations);
                section("words and other data", all - declarations);
            }
            Payload::CodeSectionEntry(b) => bodies.push(b.range().len()),
            Payload::CustomSection(c) if c.name() == "name" => {
                if let KnownCustom::Name(r) = c.as_known() {
                    for n in r {
                        if let Ok(Name::Function(m)) = n {
                            for x in m {
                                let x = x.unwrap();
                                names.insert(x.index, x.name.to_string());
                            }
                        }
                    }
                }
            }
            Payload::CustomSection(c) if c.name() != "name" => {
                section(&format!("section {}", c.name()), c.range().len())
            }
            _ => {}
        }
    }
    for (i, n) in bodies.into_iter().enumerate() {
        let name = names
            .get(&(i as u32 + imported))
            .cloned()
            .unwrap_or_else(|| format!("function {i}"));
        *out.entry(name).or_insert(0) += n as i64;
    }
    Some(out)
}

/// What `b` has that `a` has not, largest first.
fn grown(label: &str, a: &str, b: &str) {
    let (Some(a), Some(b)) = (parts(a), parts(b)) else {
        return;
    };
    let mut rows: Vec<(String, i64)> = b
        .iter()
        .map(|(k, n)| (k.clone(), n - a.get(k).copied().unwrap_or(0)))
        .filter(|(_, d)| *d != 0)
        .collect();
    rows.sort_by_key(|(_, d)| -d);
    eprintln!("{label}:");
    for (k, d) in rows {
        eprintln!("    {d:>6}  {k}");
    }
}

/// A build's shipped bytes, and its core module's without its names. Budgets are
/// the shipped bytes; whether a second use costs no more is the core's, which a
/// section's encoded length (two bytes, then three past 16,384) doesn't move.
#[derive(Clone, Copy, Debug)]
struct Measure {
    shipped: i64,
    core: i64,
}

impl std::ops::Sub for Measure {
    type Output = Measure;
    fn sub(self, o: Measure) -> Measure {
        Measure {
            shipped: self.shipped - o.shipped,
            core: self.core - o.core,
        }
    }
}

impl std::fmt::Display for Measure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.shipped.fmt(f)
    }
}

fn shipped(text: &str) -> Option<Measure> {
    let (shipped, _, core) = bytes(&[("scripts/p.pta", text)])?;
    Some(Measure { shipped, core })
}

#[test]
fn what_each_new_thing_costs_in_bytes() {
    let Some(bare) = shipped(&probe("", "", "")) else {
        return;
    };
    let of = |settings: &str, members: &str, body: &str| {
        shipped(&probe(settings, members, body)).expect("an engine")
    };
    let mut rows: Vec<(String, Measure, Measure)> = Vec::new();

    // Finding: `entity.nearby`, counted.
    let find = "        let foes = entity.nearby(Enemy, within: 5m)\n        n += foes.count\n";
    let find_again = "        n += entity.nearby(Enemy, within: 9m).count\n";
    let found = of("", "", find);
    rows.push((
        "entity.nearby(…).count".into(),
        found - bare,
        of("", "", &format!("{find}{find_again}")) - found,
    ));

    // The list functions, over a list that is found and whose items' var is read
    // already (so a closure's own read of it is not counted as the function's).
    let read =
        format!("{find}        for f in foes {{\n            n += f.Enemy.marks\n        }}\n");
    let base = of("", "", &read);
    // Each use below stands in an `if` (or a loop) that adds to `n`: what that
    // alone is.
    let wrapped = "        if n > 0 {\n            n += 1\n        }\n";
    let once = of("", "", &format!("{read}{wrapped}"));
    rows.push((
        "(an `if` that adds to a var: what each list row stands in)".into(),
        once - base,
        of(
            "",
            "",
            &format!("{read}{wrapped}{}", wrapped.replace("+= 1", "+= 2")),
        ) - once,
    ));
    let uses: [(&str, &str, &str); 6] = [
        (
            "first",
            "        if let a = foes.first {\n            n += 1\n        }\n",
            "        if let b = foes.first {\n            n += 2\n        }\n",
        ),
        (
            "last",
            "        if let a = foes.last {\n            n += 1\n        }\n",
            "        if let b = foes.last {\n            n += 2\n        }\n",
        ),
        (
            "max_by (an int key, read from the item)",
            "        if let a = foes.max_by(x => x.Enemy.marks) {\n            n += 1\n        }\n",
            "        if let b = foes.max_by(x => x.Enemy.marks) {\n            n += 2\n        }\n",
        ),
        (
            "min_by (the same key)",
            "        if let a = foes.min_by(x => x.Enemy.marks) {\n            n += 1\n        }\n",
            "        if let b = foes.min_by(x => x.Enemy.marks) {\n            n += 2\n        }\n",
        ),
        (
            "any",
            "        if foes.any(x => x.Enemy.marks > 0) {\n            n += 1\n        }\n",
            "        if foes.any(x => x.Enemy.marks > 1) {\n            n += 2\n        }\n",
        ),
        (
            "filter, looped over",
            "        for a in foes.filter(x => x.Enemy.marks > 0) {\n            n += 1\n        }\n",
            "        for b in foes.filter(x => x.Enemy.marks > 1) {\n            n += 2\n        }\n",
        ),
    ];
    for (name, first, second) in uses {
        let one = of("", "", &format!("{read}{first}"));
        let two = of("", "", &format!("{read}{first}{second}"));
        rows.push((name.into(), one - base, two - one));
    }

    // A range loop.
    let range = "        for i in 1..3 {\n            n += i\n        }\n";
    let ranged = of("", "", range);
    rows.push((
        "for i in a..b".into(),
        ranged - bare,
        of(
            "",
            "",
            &format!("{range}        for j in 2..4 {{\n            n += j\n        }}\n"),
        ) - ranged,
    ));

    // A paused call of any kind brings the mod's task system with it: what a first
    // `wait` is, in a function started as a task.
    let napper = "    var napping: Task? = none\n";
    let nap = "    fn nap() {\n        wait 1s\n        n += 1\n    }\n";
    let start = "        napping = start nap()\n";
    let waits = of(napper, nap, start);
    rows.push((
        "(a function that waits, started: the task system)".into(),
        waits - bare,
        of(
            napper,
            &format!("{nap}    fn doze() {{\n        wait 2s\n        n += 2\n    }}\n"),
            &format!("{start}        napping = start doze()\n"),
        ) - waits,
    ));

    // A timer: in a mod that waits already, and in one that does not.
    let timer = "    on every 0.5s {\n        n += 1\n    }\n";
    let other = "    on every 2s {\n        n += 2\n    }\n";
    let timed = of(napper, &format!("{nap}{timer}"), start);
    rows.push((
        "on every, in a mod that waits already".into(),
        timed - waits,
        of(napper, &format!("{nap}{timer}{other}"), start) - timed,
    ));
    let alone = of("", timer, "");
    rows.push((
        "on every, in a mod that does not wait".into(),
        alone - bare,
        of("", &format!("{timer}{other}"), "") - alone,
    ));
    grown(
        "a first timer in a mod that waits already, by what grew",
        &probe(napper, nap, start),
        &probe(napper, &format!("{nap}{timer}"), start),
    );
    grown(
        "a second timer, by what grew",
        &probe(napper, &format!("{nap}{timer}"), start),
        &probe(napper, &format!("{nap}{timer}{other}"), start),
    );

    // A spawn, where the place is read already; and a call held for what it made.
    let prefab = "    let kind: Prefab with Enemy = @game:goblin\n";
    let place =
        "        let at = entity.position\n        if at.y > 0m {\n            n += 1\n        }\n";
    let placed = of(prefab, "", place);
    let spawn = format!("{place}        let foe = world.spawn(kind, at: at)\n");
    let spawned = of(prefab, "", &spawn);
    rows.push((
        "world.spawn".into(),
        spawned - placed,
        of(
            prefab,
            "",
            &format!("{spawn}        let more = world.spawn(kind, at: at)\n"),
        ) - spawned,
    ));
    grown(
        "a first spawn, by what grew",
        &probe(prefab, "", place),
        &probe(prefab, "", &spawn),
    );
    let held = format!("{spawn}        foe.Enemy.mark()\n");
    let holding = of(prefab, "", &held);
    rows.push((
        "a call held for a spawned entity, the mod's first paused call".into(),
        holding - spawned,
        of(prefab, "", &format!("{held}        foe.Enemy.mark()\n")) - holding,
    ));
    let both = format!("{napper}{prefab}");
    let spawned_w = of(&both, nap, &format!("{start}{spawn}"));
    let holding_w = of(&both, nap, &format!("{start}{held}"));
    rows.push((
        "a call held, in a mod that waits already".into(),
        holding_w - spawned_w,
        of(
            &both,
            nap,
            &format!("{start}{held}        foe.Enemy.mark()\n"),
        ) - holding_w,
    ));

    eprintln!("== rung 9: bytes of a shipped mod, by what is used ==");
    eprintln!("a component with one handler and nothing new: {bare} B");
    eprintln!("{:<62} {:>8} {:>8}", "", "first", "second");
    for (name, first, second) in &rows {
        eprintln!("{name:<62} {first:>8} {second:>8}");
    }
    // What is used once is paid for once: no second use costs more than the first.
    for (name, first, second) in &rows {
        assert!(
            first.shipped > 0 && second.shipped > 0,
            "{name}: {first}, {second}"
        );
        assert!(
            second.core <= first.core,
            "{name}: {} then {} in the core",
            first.core,
            second.core
        );
    }
    // The budgets (the orchestrator's, 2026-11-14, set from these measurements;
    // each already has its tenth of slack in it). A list function's is what it
    // adds beyond the `if` it stands in. `max_by`, `min_by`, `any` and `filter`
    // read `x.Enemy.marks` on each item, so since lists-seams S7 their first use
    // brings the bulk read: the part's shared entry (`patina.bulk.part.<part>`),
    // the var's own (`patina.bulk.<getter>`) and the `read-entity-components`
    // import. Re-gated at measured + 10% (the owner's rule on
    // `specs/s7-measure.md`: at 100 entities `max_by`'s own cost falls from 92
    // to 50 µs): measured 864, 864, 851 and 916 bytes; a second use 92, 92, 79,
    // 144.
    let row = |name: &str| {
        rows.iter()
            .find(|(n, ..)| n.starts_with(name))
            .map(|(_, first, second)| (first.shipped, second.shipped))
            .unwrap_or_else(|| panic!("no row `{name}`"))
    };
    let wrapper = row("(an `if`").0;
    for (name, budget) in [
        ("first", 60),
        ("last", 60),
        ("max_by", 951),
        ("min_by", 951),
        ("any", 937),
        ("filter", 1_008),
    ] {
        let (first, second) = row(name);
        gate(&format!("`{name}`, a first use"), first - wrapper, budget);
        gate(&format!("`{name}`, a second use"), second - wrapper, budget);
    }
    // A timer on the engine's own entity timers: measured 1,563 and 258 (1,732
    // and 258 in a mod that does not wait), each gated at that and a tenth. As a
    // paused call each a timer was 3,716 and 1,914, gated at 4,100 and 2,100.
    let (first, further) = row("on every, in a mod that waits already");
    gate("a first timer in a mod that already waits", first, 1_719);
    gate("each further timer", further, 284);
    let (first, further) = row("on every, in a mod that does not wait");
    gate("a first timer in a mod that does not wait", first, 1_905);
    gate("each further timer, there", further, 284);
    let (first, second) = row("world.spawn");
    // reach (O8, 2026-12-04): measured 2,142 before; a spawn goes into the world the
    // code's entity is in, so the first one brings the engine's `world-spaces`
    // import and the lookup (`patina.host.here.space`, `here.set`, two globals), and
    // writes the world's id: 2,744. Re-gated at measured + 10% under the owner's
    // delegation.
    gate("a first spawn", first, 3_020);
    gate("a second spawn", second, 60);
}

/// A budget: `measured` bytes of a shipped mod are at most `budget`.
fn gate(what: &str, measured: i64, budget: i64) {
    eprintln!("gate: {what}: {measured} (budget {budget})");
    assert!(
        measured <= budget,
        "{what}: {measured} B is over its budget of {budget}"
    );
}

/// The example's three scripts on the base library (base-vitals' `Health`,
/// base-logic's `Button`, base-items' `CoinPurse`), as the ladder builds them
/// [ladder-on-base].
#[test]
fn what_the_examples_mod_is() {
    let folder = "examples/scripts/04-tower-defense";
    let files: Vec<(String, String)> = ["tower", "enemy", "waves"]
        .iter()
        .map(|name| {
            (
                format!("scripts/{name}.pta"),
                read(&format!("{folder}/{name}.pta")),
            )
        })
        .collect();
    let all: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let Some(o) = build_on(
        &all,
        &[
            "base-blocks",
            "base-items",
            "base-use",
            "base-logic",
            "base-vitals",
        ],
    ) else {
        return;
    };
    let (shipped, with_names, _) = bytes_of(o);
    eprintln!(
        "== rung 9: the tower defense (tower, enemy and waves, on the base library): {with_names} B, shipped {shipped} B =="
    );
}
