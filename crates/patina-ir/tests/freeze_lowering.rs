//! Rung 8 (the freeze spell): what lowering makes of a match on a case's values or
//! on what an entity is, of a call through a trait, of a query and of a loop over
//! its list. The matches are run by the PIR interpreter; the rest ends at entries
//! the host backend provides, so their code is read.

mod support;

use crate::support::{compile, diagnostics};
use patina_interp::front::render;
use patina_interp::world::{PLAYER, World};

const READINGS: &str = "enum Cause { wind, rain }
enum Reading { calm, hot(by: int), gone(why: Cause, after: time, left: int) }
";

/// A case's values under the arm's own names, in order; `_` skips one, a label
/// says which one a name is, and a case named alone takes none [A3].
#[test]
fn a_match_takes_a_cases_values() {
    let c = compile(&format!(
        "{READINGS}
component Gauge {{
    sync var out = 0
    sync var cause = 0

    fn read(r: Reading) -> int {{
        return match r {{
            .calm => 1
            .hot(by) => by + 100
            .gone(why, _, left: n) => {{
                cause = match why {{
                    .wind => 7
                    .rain => 8
                }}
                return n * 2
            }}
        }}
    }}

    on use(by: Player) {{
        out = read(.calm) * 1000000 + read(.hot(5)) * 1000 + read(.gone(.rain, after: 3s, left: 21))
    }}
}}
"
    ));
    let mut w = World::new(&c);
    w.call("Gauge.use", &PLAYER).unwrap();
    assert_eq!(w.int("Gauge", "out"), 1_000_000 + 105_000 + 42);
    assert_eq!(w.int("Gauge", "cause"), 8);
}

/// As a statement, with `else`, and with a case that names none of its values.
#[test]
fn a_match_on_values_as_a_statement() {
    let c = compile(&format!(
        "{READINGS}
component Gauge {{
    sync var hot = 0
    sync var other = 0

    fn note(r: Reading) {{
        match r {{
            .hot(amount) => {{ hot += amount }}
            .gone => {{ other += 10 }}
            else => {{ other += 1 }}
        }}
    }}

    on use(by: Player) {{
        note(.hot(4))
        note(.hot(5))
        note(.calm)
        note(.gone(.wind, after: 1s, left: 0))
    }}
}}
"
    ));
    let mut w = World::new(&c);
    w.call("Gauge.use", &PLAYER).unwrap();
    assert_eq!((w.int("Gauge", "hot"), w.int("Gauge", "other")), (9, 11));
}

/// A name an arm gives a value is kept across a wait in that arm, with the paused
/// call, as any local is.
#[test]
fn a_cases_value_is_kept_across_a_wait_in_its_arm() {
    let c = compile(&format!(
        "{READINGS}
component Gauge {{
    sync var out = 0
    var running: Task? = none

    fn slowly(r: Reading) {{
        match r {{
            .hot(by) => {{
                wait 1s
                out = by + 1
            }}
            .gone(_, after, left: n) => {{
                wait after
                out = n
            }}
            else => {{}}
        }}
    }}

    on use(by: Player) {{
        running = start slowly(.gone(.wind, after: 2s, left: 33))
    }}
}}
"
    ));
    let mut w = World::new(&c);
    w.call("Gauge.use", &PLAYER).unwrap();
    w.advance(5).unwrap();
    assert_eq!(w.int("Gauge", "out"), 0);
    w.run(200).unwrap();
    assert_eq!(w.int("Gauge", "out"), 33);
}

fn said(src: &str) -> String {
    render(src, &diagnostics(src))
}

/// What a match on values refuses: the wrong number of names, a label that is not
/// the value's, a case that isn't one, a missing case.
#[test]
fn a_match_on_values_is_checked() {
    let src = format!(
        "{READINGS}
component Gauge {{
    fn read(r: Reading) -> int {{
        return match r {{
            .calm(x) => 1
            .hot(a, b) => 2
            .gone(why, after, right: n) => 3
            .melted => 4
        }}
    }}
}}
"
    );
    let got = said(&src);
    let want = [
        "P0714 `.calm` carries 0 values, and this arm names 1.",
        "P0714 `.hot` carries 1 value, and this arm names 2.",
        "P0714 the value here is `left`, not `right`.",
        "P0207 `Reading` has no case `melted`",
    ];
    for w in want {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    let missing = format!(
        "{READINGS}
component Gauge {{
    fn read(r: Reading) -> int {{
        return match r {{
            .calm => 1
        }}
    }}
}}
"
    );
    let got = said(&missing);
    assert!(
        got.contains("P0712 this match doesn't cover `.hot`, `.gone`"),
        "{got}"
    );
}

/// A match on what an entity is: a player, or anything else. The player lookup is
/// the host backend's; the arm's name is that player.
#[test]
fn a_match_on_an_entity_asks_whether_it_is_a_player() {
    let c = compile(
        "component Staff {
    sync var slowed = 0s

    fn slow_for(target: Entity) -> time {
        return match target {
            Player => 2s
            else   => 5s
        }
    }

    fn greet(target: Entity) {
        match target {
            who: Player => { who.tell(\"Hello\") }
            else => {}
        }
    }

    fn narrowed(target: Entity) {
        match target {
            Player => { target.tell(\"You\") }
            else => {}
        }
    }

    on use(by: Player) {
        slowed = slow_for(entity)
    }
}
",
    );
    let pir = c.pir("Staff.slow_for");
    assert!(pir.contains("patina.host.find_player"), "{pir}");
    for f in ["Staff.greet", "Staff.narrowed"] {
        let pir = c.pir(f);
        assert!(pir.contains("patina.host.find_player"), "{f}:\n{pir}");
    }
}

/// What a match by type refuses: no `else`, an arm that is no player, and a type
/// arm over something that is no entity.
#[test]
fn a_match_by_type_is_checked() {
    let src = "enum Phase { waiting, playing }
component Staff {
    fn a(target: Entity) -> int {
        return match target {
            Player => 1
        }
    }
    fn b(target: Entity) -> int {
        return match target {
            Zombie => 1
            .big => 2
            else => 3
        }
    }
    fn c(step: Phase) -> int {
        return match step {
            Player => 1
            else => 2
        }
    }
    fn d(n: int) -> int {
        return match n {
            else => 2
        }
    }
}
";
    let got = said(src);
    let want = [
        "P0712 this match needs `else`: `target` can be any entity",
        "P0716 `target` is an entity: its arms are `Player`, `Entity` (with what it carries) and `else` in this compiler.",
        "P0716 Only an entity can be matched by type, and `step` is a Phase.",
    ];
    for w in want {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    // An int is matched by its values since lang-core-1 (C18): `else` alone is all.
    assert!(!got.contains("P0903"), "{got}");
    assert_eq!(
        got.matches("P0716 `target` is an entity").count(),
        2,
        "{got}"
    );
}

const FREEZABLE: &str = "trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool
}
component Ice: Freezable {
    sync var frozen = false
    pub fn freeze(duration: time) acts { frozen = true }
    fn is_frozen() -> bool => frozen
}
";

/// A call through a trait goes to the entry for the trait's function, with the
/// thing (its entity and the component that offers) before the arguments; the
/// run's frames go to the host before it and are read again after.
#[test]
fn a_call_through_a_trait_is_one_entry_whoever_offers() {
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let c = patina_ir::opt::without(|| {
        compile(&format!(
            "{FREEZABLE}
component Nova {{
    sync var hits = 0

    fn chill(thing: Freezable, long: time) -> bool {{
        thing.freeze(long)
        return thing.is_frozen()
    }}

    fn where_is(thing: Freezable) -> Entity {{
        return thing.entity
    }}
}}
"
        ))
    });
    let pir = c.pir("Nova.chill");
    // The thing is three values, then the time.
    assert!(
        pir.contains(
            "fn Nova.chill(%0: I32, %1: I64, %2: I64, %3: I64, %4: I64, %5: I64, %6: F64)"
        ),
        "{pir}"
    );
    let flush = pir.find("patina.frames.flush").expect("frames go first");
    let call = pir.find("call patina.trait.Freezable.freeze(%3, %4, %5, %6)");
    let reload = pir.find("patina.frames.reload").expect("frames come back");
    let call = call.unwrap_or_else(|| panic!("{pir}"));
    assert!(flush < call && call < reload, "{pir}");
    assert!(
        pir.contains("call patina.trait.Freezable.is_frozen(%3, %4, %5)"),
        "{pir}"
    );
    // A thing's entity is its first two values.
    let pir = c.pir("Nova.where_is");
    let copies = |from: &str| {
        pir.lines()
            .any(|l| l.trim_end().ends_with(&format!("= {from}")))
    };
    assert!(copies("%3") && copies("%4"), "{pir}");
}

/// A query is the host backend's entry for what is looked for; the loop reads each
/// item from the list in place, and a list's count is its length.
#[test]
fn a_query_and_a_loop_over_its_list() {
    let c = compile(&format!(
        "{FREEZABLE}
component Nova {{
    let radius = 6m
    sync var found = 0

    fn cast(at: Vec3) {{
        for thing in world.all(Freezable, within: radius, of: at) {{
            thing.freeze(5s)
        }}
    }}

    fn cast_counting(at: Vec3) {{
        for thing in world.all(Freezable, within: radius, of: at) {{
            thing.freeze(5s)
            found += 1
        }}
    }}

    fn count_all() -> int {{
        let all = world.all(Freezable)
        return all.count
    }}

    fn own(at: Vec3) {{
        for ice in world.all(Ice, within: 2m, of: at) {{
            ice.Ice.freeze(1s)
        }}
    }}
}}
"
    ));
    // A loop that only calls the trait's function, its argument a constant, is one
    // call of the each entry over the list's rows [lists-seams S6].
    let pir = c.pir("Nova.cast");
    assert!(
        pir.contains("call patina.query.trait.Freezable(1i32, "),
        "{pir}"
    );
    assert!(pir.contains("call patina.each.Freezable.freeze("), "{pir}");
    assert!(
        !pir.contains("call patina.trait.Freezable.freeze("),
        "{pir}"
    );
    // One that does more is a call a thing: a thing is three eight-byte values,
    // read where the loop stands in the list.
    let pir = c.pir("Nova.cast_counting");
    assert!(
        pir.contains("call patina.query.trait.Freezable(1i32, "),
        "{pir}"
    );
    for offset in ["+0", "+8", "+16"] {
        assert!(
            pir.contains("load.I64 %") && pir.contains(offset),
            "{offset}:\n{pir}"
        );
    }
    assert!(pir.contains("call patina.trait.Freezable.freeze("), "{pir}");
    assert!(
        pir.contains("24i32"),
        "the next item is 24 bytes on:\n{pir}"
    );

    let pir = c.pir("Nova.count_all");
    assert!(
        pir.contains("call patina.query.trait.Freezable(0i32, "),
        "{pir}"
    );
    assert!(pir.contains("ExtendU"), "{pir}");

    // A component of the mod: entities, sixteen bytes each, and the loop's name
    // is known to carry it.
    let pir = c.pir("Nova.own");
    assert!(
        pir.contains("call patina.query.component.Ice(1i32, "),
        "{pir}"
    );
    assert!(
        pir.contains("24i32") && pir.contains("call patina.remote.Ice.freeze("),
        "{pir}"
    );
}

/// A thing found in the world is kept across a wait and by a task (it is found
/// again by its lasting id), and not in a var yet; a list lives inside one run, and
/// a loop over one holds no wait.
#[test]
fn what_is_found_is_not_kept() {
    let src = format!(
        "{FREEZABLE}
component Nova {{
    var kept: Freezable? = none
    var list: [Freezable] = []
    var running: Task? = none

    fn later(thing: Freezable) {{
        wait 1s
        thing.freeze(1s)
    }}

    fn slow() {{
        wait 1s
    }}

    fn loops(at: Vec3) {{
        for ice in world.all(Ice, within: 2m, of: at) {{
            wait 1s
        }}
        for thing in world.all(Freezable) {{
            slow()
        }}
        for thing in world.all(Freezable) {{
            running = start later(thing)
        }}
        let all = world.all(Freezable)
        wait 2s
    }}
}}
"
    );
    let got = said(&src);
    // A list of things is kept across a wait since lang-core-2 (stage 3), and a
    // thing or a list of them in a var since stage 6; a loop over a list of things
    // may not wait inside it.
    let want = [
        "P0819 a loop over a list of entities can't `wait` inside it in this compiler yet: an entity gone while it waits would move the items after it.",
    ];
    for w in want {
        assert!(got.contains(w), "{w}\n--\n{got}");
    }
    assert_eq!(got.matches("P0407").count(), 0, "{got}");
    // `later(thing)` waits with its thing in reach, and is started with one.
    assert_eq!(got.matches("P0819").count(), 2, "{got}");
    assert!(!got.contains("`thing`"), "{got}");
}
