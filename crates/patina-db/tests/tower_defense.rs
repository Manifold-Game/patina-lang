//! Rung 9 (the tower defense): `examples/scripts/04-tower-defense`, and each rule it
//! brought, as the checker gives it.
//!
//! - Rates (`2/s`) and what they do with times [T5].
//! - `on every`: a timer, how often it runs (`t1`), and what its code may not do.
//! - Ranges after `for … in` [T4], and a `while` that can never end (`t4`).
//! - Lists as values and what they are asked [T3]: `first`, `last`, `max_by`,
//!   `min_by`, `any`, `filter`, with closures written in place (`t2`), and the `?`
//!   values they give (`t3`). `entity.nearby`, `world.count`, `max` and `min`.

mod review_sema_support;
use review_sema_support::{Out, build, probe, read};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

/// A rate is so many a second. One over a rate is a time, a number over a time is a
/// rate, a rate for a time is a plain number; rates compare, add and scale.
#[test]
fn a_rate_and_a_time() {
    let Some(o) = probe(
        "component Tower {
    let fire_rate = 2/s
    let slow: rate = 0.5/s
    var shots = 0.0
    var fast = false
    on use(by: Player) {
        let between: time = 1 / fire_rate
        let again: rate = 3 / between
        shots = fire_rate * 10s
        fast = fire_rate > slow
        let twice: rate = fire_rate * 2 + slow
        let wrong: time = fire_rate
        let also: distance = 1 / fire_rate
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0301", 12, "fire_rate".to_string()),
            ("P0301", 13, "1 / fire_rate".to_string()),
        ]
    );
    assert_eq!(
        o.errors()[0].message,
        "`wrong` must be a time, but this is a rate"
    );
}

/// `t1`, in the example's words: `every` takes how long between runs, and a rate is
/// how often.
#[test]
fn t1_a_rate_is_not_a_time() {
    let Some(o) = probe(
        "component Tower {
    let fire_rate = 2/s
    var shots = 0
    on every fire_rate {
        shots += 1
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0510", 4, "fire_rate")
    );
    assert_eq!(
        e.message,
        "`every` takes a time, but `fire_rate` is a rate (per second)."
    );
    // The example's help says "between shots"; the compiler cannot know what a
    // timer's runs are, and says "between runs".
    assert_eq!(
        e.help,
        "The time between runs is one over the rate: `every 1 / fire_rate`. With 2/s, that's every 0.5s."
    );
    assert_eq!(e.fix, "Use 1 / fire_rate");
    assert!(o.fixed().contains("    on every 1 / fire_rate {\n"));

    // The example's own file says the same on the same line, and nothing before it.
    let t1 = read("examples/scripts/04-tower-defense/mistakes/t1.pta");
    let expect = read("examples/scripts/04-tower-defense/mistakes/t1.expect.json");
    assert!(
        expect.contains(&format!("\"message\": \"{}\"", e.message)),
        "{expect}"
    );
    assert!(t1.contains("    on every fire_rate {"));
}

/// How often is a time, whatever it is worked out from; anything else says what it
/// is. A sum of rates is parenthesised by the fix.
#[test]
fn every_takes_a_time() {
    let Some(o) = probe(
        "component Tower {
    let fire_rate = 2/s
    let damage = 5
    var shots = 0
    on every damage { shots += 1 }
    on every fire_rate + fire_rate { shots += 1 }
    on every 1 / fire_rate { shots += 1 }
    on every 0.5s { shots += 1 }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    assert_eq!(
        seen(&o),
        [
            ("P0510", 5, "damage".to_string()),
            ("P0510", 6, "fire_rate + fire_rate".to_string()),
        ]
    );
    assert_eq!(e[0].message, "`every` takes a time, but this is an int.");
    assert_eq!(e[1].fix, "Use 1 / (fire_rate + fire_rate)");
}

/// A timer's code runs and is done: it cannot `wait`, itself or through what it
/// calls. And it is server code: `predicted` is not for it.
#[test]
fn a_timers_code_cannot_wait() {
    let Some(o) = probe(
        "component Tower {
    needs lib: Lib
    var shots = 0
    on every 1s {
        wait 2s
        shots += 1
    }
    on every 2s {
        lib.slow()
    }
    predicted on every 3s {
        shots += 1
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0806", 5, "wait".to_string()),
            ("P0806", 9, "lib.slow()".to_string()),
            ("P0830", 11, "predicted".to_string()),
        ]
    );
    assert_eq!(
        o.errors()[0].message,
        "`wait` pauses here, and a timer's code can't wait in this compiler yet"
    );
}

/// `for i in a..b` counts every whole number from `a` to `b`, `b` included. The ends
/// are ints; a range is written only there.
#[test]
fn a_range_counts_whole_numbers() {
    let Some(o) = probe(
        "component Waves {
    let wave_count = 20
    var total = 0
    on use(by: Player) {
        for number in 1..wave_count {
            for i in 1..(5 + number * 2) {
                total += i
            }
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let Some(o) = probe(
        "component Waves {
    var total = 0
    on use(by: Player) {
        for t in 1s..3s { total += 1 }
        let r = 1..3
        for i in 1..3 { i = 2 }
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    // `let r = 1..3` is a range kept in a local since lang-core-1 (T4).
    assert_eq!(
        seen(&o)[..2],
        [
            ("P0301", 4, "1s".to_string()),
            ("P0301", 4, "3s".to_string()),
        ]
    );
    assert_eq!(
        e[0].message,
        "a range's start must be an int, but this is a time"
    );
    // The loop's own name cannot be assigned: it is a `let` of each pass.
    assert_eq!(e[2].line, 6);
}

/// `t4`, in the example's words: a `while` that nothing can end inside the run.
#[test]
fn t4_a_loop_that_never_waits() {
    let Some(o) = probe(
        "component Waves {
    needs lib: Lib
    var lives = 3
    fn run() {
        while world.all(Lib).count > 0 && lives > 0 { }
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0821", 5, "while"));
    assert_eq!(
        e.message,
        "This loop never waits, so it would run forever in one tick."
    );
    assert_eq!(
        e.help,
        "Use `wait until world.all(Lib).count == 0 || lives <= 0`. It pauses until then, and the rest of the world carries on meanwhile."
    );
    assert_eq!(e.fix, "Use wait until");
    assert!(
        o.fixed().contains(
            "        wait until world.all(Lib).count == 0 || lives <= 0
"
        ),
        "{}",
        o.fixed()
    );
}

/// The rule fires only where it is sure. Each of these loops can end, or might:
/// the code writes what the condition reads, leaves, waits, or calls something that
/// could change a var the condition reads.
#[test]
fn a_loop_that_can_end_is_left_alone() {
    let Some(o) = probe(
        "component Waves {
    needs lib: Lib
    var lives = 3
    var n = 0
    fn counts() {
        var i = 0
        while i < 10 { i += 1 }
        while lives > 0 { lives -= 1 }
        while lives > 0 { lib.bump() }
        while lives > 0 { n = lib.risky(n) ?? return }
    }
    fn leaves() {
        while n >= 0 { return }
    }
    fn pauses() {
        while lives > 0 { wait 1s }
        while lives > 0 { lib.slow() }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), []);
}

/// And these cannot: nothing the condition reads is written, and nothing leaves.
/// What the world holds does not change inside a run, whatever the run asks for.
#[test]
fn a_loop_that_cannot_end_is_an_error() {
    let Some(o) = probe(
        "component Waves {
    needs lib: Lib
    var lives = 3
    var n = 0
    fn a() {
        while true { n += 1 }
    }
    fn b() {
        while lives > 0 { n += 1 }
    }
    fn c() {
        while world.all(Lib).count > 0 { lib.bump() }
    }
    fn d() {
        for thing in world.all(Lib) {
            while n < 3 { thing.despawn() }
        }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0821", 6, "while".to_string()),
            ("P0821", 9, "while".to_string()),
            ("P0821", 12, "while".to_string()),
            ("P0821", 16, "while".to_string()),
        ]
    );
    // A loop with code in it has no one-line fix.
    assert_eq!(o.errors()[1].fix, "");
}

/// A setting may point at a placed thing: a `Marker`, a `Path`, or a thing that
/// carries one of the mod's components (`let lever: Button`), whose events the
/// component hears (`on lever.pressed`). A prefab may say what its things carry.
/// None of the placed ones has a default: it is picked in the viewport.
#[test]
fn settings_point_at_placed_things_and_prefabs() {
    let Some(o) = probe(
        "component Button {
    pub event pressed()
    on use(by: Player) { emit pressed() }
}
component Enemy {
    var hurt = 0
}
component Waves {
    let spawn_point: Marker
    let road: Path
    let start_button: Button
    let goblin: Prefab with Enemy = @game:goblin
    var presses = 0
    on start_button.pressed {
        presses += 1
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), []);
    let Some(o) = probe(
        "component Enemy {
    var hurt = 0
}
component Waves {
    let lever: Buton
    let other: Marker = 3
    let goblin: Prefab with Enemi = @game:goblin
    let sound: Prefab = @game:arrow_shot
    let spot: Marker
    var presses = 0
    on spot.pressed { presses += 1 }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let said: Vec<(u32, &str, &str)> = e
        .iter()
        .map(|e| (e.line, e.token.as_str(), e.message.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            (5, "Buton", "there is no type `Buton`"),
            (
                6,
                "3",
                "`other` points at a placed thing, which is picked in the viewport, not written"
            ),
            (7, "Enemi", "there is no component `Enemi`"),
            (
                8,
                "@game:arrow_shot",
                "`sound` is a Prefab, but its default is a Sound"
            ),
            (11, "spot.pressed", "there is no event `spot.pressed`"),
        ],
        "{e:#?}"
    );
}

/// What the list tests share: a `Health` that stands in for the base library's, and
/// an `Enemy` that needs it, as the example's does.
const FOES: &str = "component Health {
    let max = 10
    sync var current = 10
    pub fn left() -> int {
        return current
    }
    pub fn hurt(amount: int) {
        current = max(current - amount, 0)
    }
}
component Enemy {
    needs health: Health
    var marks = 0
    pub fn mark() {
        marks += 1
    }
}
";

/// A list is a value inside a run: held in a local, handed to a function and given
/// back, and asked for its first, its last, its greatest and least by a key, whether
/// any item is some way, and which are. An item of what a query for `Enemy` found
/// has what `Enemy` needs, so `foe.Health` asks for no `with` [T8].
#[test]
fn a_list_is_asked() {
    let Some(o) = probe(&format!(
        "{FOES}component Tower {{
    let range = 12m
    var shots = 0
    var seen = 0
    on use(by: Player) {{
        let foes = entity.nearby(Enemy, within: range)
        seen = foes.count + world.count(Enemy)
        let weak = foes.min_by(foe => foe.Health.left())
        let strong = pick(foes)
        let hurt = foes.filter(foe => foe.Health.left() < 10)
        if foes.any(foe => foe.Health.left() == 0) {{ shots = 0 }}
        if let foe = foes.first {{ foe.Health.hurt(1) }}
        if let foe = hurt.last {{ foe.Enemy.mark() }}
        if let foe = weak {{ foe.Health.hurt(2) }}
        if let foe: Entity with Health = strong {{ foe.Health.hurt(3) }}
        for foe in hurt {{ foe.Enemy.mark() }}
        shots = min(max(shots - 1, 0), 9)
    }}
    fn pick(foes: [Entity with Enemy]) -> Entity? {{
        return foes.max_by(foe => foe.Health.left() + shots)
    }}
}}
"
    )) else {
        return;
    };
    o.clean();
}

/// `t2`, in the example's words: a component is not something to order by.
#[test]
fn t2_max_by_needs_something_it_can_compare() {
    let Some(o) = probe(&format!(
        "{FOES}component Tower {{
    var shots = 0
    on use(by: Player) {{
        let foes = entity.nearby(Enemy, within: 12m)
        let strongest = foes.max_by(foe => foe.Health)
        let wrong = foes.min_by(foe => foe.Health.left() > 3)
    }}
}}
"
    )) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e.len(), 2, "{e:#?}");
    assert_eq!(
        (e[0].code, e[0].line, e[0].token.as_str()),
        ("P0917", 22, "Health")
    );
    assert_eq!(
        e[0].message,
        "`max_by` needs something it can compare, but `foe.Health` is a component."
    );
    assert_eq!(
        e[0].help,
        "Pick a number from it, like `foe.Health.current`."
    );
    assert_eq!(e[0].fix, "Use foe.Health.current");
    assert!(
        o.fixed().contains("foes.max_by(foe => foe.Health.current)"),
        "{}",
        o.fixed()
    );
    assert_eq!(
        e[1].message,
        "`min_by` needs something it can compare, but this is a bool."
    );
}

/// `t3`, in the example's words: the first of what was found near may not be there,
/// and inside the `if let` that found out, the name it gave is the one to use. The
/// reason comes through a `match` whose arms all have it, as the example's does.
#[test]
fn t3_a_value_that_might_be_none() {
    let Some(o) = probe(&format!(
        "{FOES}enum Aim {{ first, nearest, strongest }}
component Tower {{
    let aim = Aim.first
    on use(by: Player) {{
        let foes = entity.nearby(Enemy, within: 12m)
        let target = match aim {{
            .first     => foes.max_by(foe => foe.Health.left())
            .nearest   => foes.first
            .strongest => foes.min_by(foe => foe.Health.left())
        }}
        if let foe = target {{
            target.Health.hurt(1)
        }}
        let other = world.all(Enemy).last
        other.Health.hurt(1)
    }}
}}
"
    )) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e.len(), 2, "{e:#?}");
    assert_eq!(
        (e[0].code, e[0].line, e[0].token.as_str()),
        ("P0329", 29, "target")
    );
    assert_eq!(
        e[0].message,
        "`target` might be none: there may be no enemy in range."
    );
    assert_eq!(
        e[0].help,
        "Inside `if let foe = target`, use `foe`. It's the same enemy, and it's known to be there."
    );
    assert_eq!(e[0].fix, "Use foe");
    assert!(o.fixed().contains("            foe.Health.hurt(1)\n"));
    // Outside any `if let`, and from a query with no range.
    assert_eq!(
        e[1].message,
        "`other` might be none: there may be no enemy."
    );
    assert_eq!(
        e[1].help,
        "Check it first: `if let found = other { … }` runs only when there is one, and `found` is it."
    );
}

/// A closure computes a value for a list function and is nothing else: not a place
/// to wait (a `let` may keep one for a list function, since lang-core-1). What a list has says so when it is asked wrongly.
#[test]
fn a_closure_is_only_what_a_list_function_takes() {
    let Some(o) = probe(&format!(
        "{FOES}component Tower {{
    needs lib: Lib
    var shots = 0
    on use(by: Player) {{
        let foes = world.all(Enemy)
        let f = foe => foe.Health.left()
        let a = foes.max_by(foe => lib.slow_n(1))
        let b = foes.max_by
        let c = foes.first()
        let d = foes.sort_by(foe => foe.Health.left())
        let e = foes.any(1, 2)
        let g = max(1, 2s)
    }}
}}
"
    )) else {
        return;
    };
    let said: Vec<(&str, u32, String)> = seen(&o);
    // `let f = foe => …` keeps a closure since lang-core-1, for a list function
    // to take later; unused, it says nothing.
    assert_eq!(
        said,
        [
            ("P0822", 24, "lib.slow_n(1)".to_string()),
            ("P0212", 25, "max_by".to_string()),
            ("P0211", 26, "first".to_string()),
            // `sort_by` is a list's since lang-core-2: line 27 says nothing.
            ("P0916", 28, "any".to_string()),
            ("P0311", 29, "2s".to_string()),
        ],
        "{:#?}",
        o.errors()
    );
    assert_eq!(
        o.errors()[0].message,
        "`slow_n` waits, and a closure computes a value and nothing else: it can't `wait`."
    );
}

/// A var of a component on another entity is read by its name, as the example
/// reads `foe.Health.current`: the read is a call of a function made for it, so it
/// costs what a call that only reads costs, and a var nobody reads that way has no
/// such function.
#[test]
fn another_entitys_var_is_read() {
    let Some(o) = probe(&format!(
        "{FOES}component Tower {{
    var best = 0
    on use(by: Player) {{
        let foes = entity.nearby(Enemy, within: 12m)
        if let foe = foes.max_by(foe => foe.Health.current) {{
            best = foe.Health.current + foe.Health.max
        }}
    }}
}}
"
    )) else {
        return;
    };
    o.clean();
    let linked = o.build.linked.as_ref().unwrap();
    let names: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.contains("#get"))
        .collect();
    assert_eq!(
        names
            .iter()
            .filter(|n| n.starts_with("Health.current#get"))
            .count(),
        1,
        "{names:?}"
    );
    // `marks` is read by nobody outside `Enemy`.
    assert!(!names.iter().any(|n| n.contains("marks")), "{names:?}");
    // Changing it is still its own component's to do.
    let Some(o) = probe(&format!(
        "{FOES}component Tower {{
    on use(by: Player) {{
        for foe in world.all(Enemy) {{ foe.Health.current = 0 }}
    }}
}}
"
    )) else {
        return;
    };
    assert_eq!(o.codes(), ["P0213"]);
}

/// What `enemy.pta` and `waves.pta` reach beyond their own entity: a spawned thing
/// (which carries what its prefab says), the world's own component, the owner of
/// what killed it, a component the owner may not carry, and the path follower the
/// base library gives, which the engine moves.
#[test]
fn the_world_is_reached() {
    let Some(o) = probe(
        "component CoinPurse {
    var coins = 0
    pub fn add(amount: int) { coins += amount }
}
component Waves {
    let spawn_point: Marker
    let road: Path
    let goblin: Prefab with Enemy = @game:goblin
    let brute: Prefab with Enemy = @game:brute
    sync var lives = 20
    on use(by: Player) {
        let kind = if lives > 10 { brute } else { goblin }
        let foe = world.spawn(kind, at: spawn_point.position)
        if !foe.pending { foe.PathFollower.follow(road) }
        if let it = by.entity_within(5m) {
            it.owner?.CoinPurse?.add(1)
        }
    }
    pub fn lose_lives(amount: int) {
        lives = max(lives - amount, 0)
    }
}
component Enemy {
    needs mover: PathFollower
    let leak = 1
    var far = 0.0
    on mover.arrived {
        far = mover.progress
        world.Waves.lose_lives(leak)
        entity.despawn()
    }
    on use(by: Player) {
        by.owner?.CoinPurse?.add(5)
        mover.follow(entity.Enemy.leak)
    }
}
",
    ) else {
        return;
    };
    let said: Vec<(u32, String, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.message))
        .collect();
    // One mistake, on purpose: a path is wanted, and `leak` is an int.
    assert_eq!(said.len(), 1, "{said:#?}");
    assert_eq!(said[0].0, 34);
}

/// An event may carry values [T7]: declared with their types, sent in order, and
/// named by whoever hears it, as many as it wants from the first.
#[test]
fn an_event_carries_values() {
    let script = |enemy: &str| {
        format!(
            "component Health {{
    let max = 10
    sync var current = 10
    pub event died(by: Entity, at: int)
    pub fn hurt(amount: int, by: Entity) {{
        current = max(current - amount, 0)
        if current == 0 {{ emit died(by, at: amount) }}
    }}
}}
component Enemy {{
    needs health: Health
    var killed_by: int = 0
{enemy}
}}
"
        )
    };
    // Heard with both values, with one, with none, and with the type written.
    let Some(o) = probe(&script(
        "    on health.died(by: Entity, at) {
        killed_by = at
        if by.pending { killed_by = 0 }
    }",
    )) else {
        return;
    };
    let sema: Vec<_> = o
        .errors()
        .into_iter()
        .filter(|e| e.file.ends_with(".pta"))
        .collect();
    assert!(sema.is_empty(), "{sema:#?}");
    // What is wrong where it is declared, sent and heard.
    let Some(o) = probe(&script(
        "    event marked(note: text, n)
    on health.died(by: int, at, more) {
        killed_by = at
    }
    fn mark() {
        emit marked()
    }",
    )) else {
        return;
    };
    let said: Vec<(&str, u32, String)> = seen(&o);
    assert_eq!(
        said,
        [
            ("P0511", 13, "text".to_string()),
            ("P0411", 13, "n".to_string()),
            ("P0503", 14, "by".to_string()),
            ("P0502", 14, "more".to_string()),
            // Sent with neither of its values.
            ("P0313", 18, String::new()),
            ("P0313", 18, String::new()),
        ],
        "{:#?}",
        o.errors()
    );
    assert_eq!(
        o.errors()[2].message,
        "`health.died`'s by is an Entity, so it can't be an int"
    );
    let Some(o) = probe(&script(
        "    fn test() {
        health.hurt(1)
    }",
    )) else {
        return;
    };
    assert_eq!(o.only().line, 14);
}

/// A call that gives nothing, made on what the function has just spawned, is held
/// and made when the entity exists: the checker makes a function for it, and starts
/// that when the entity is still to come. One function for each callee a component
/// calls that way; none for a call that gives something back.
#[test]
fn a_call_on_what_was_just_spawned_is_held() {
    let Some(o) = probe(
        "component Enemy {
    var marks = 0
    pub fn mark(times: int) { marks += times }
    pub fn count() -> int { return marks }
}
component Waves {
    let spawn_point: Marker
    let road: Path
    let goblin: Prefab with Enemy = @game:goblin
    var made = 0
    on use(by: Player) {
        let foe = world.spawn(goblin, at: spawn_point.position)
        foe.PathFollower.follow(road)
        foe.Enemy.mark(2)
        foe.Enemy.mark(3)
        made = foe.Enemy.count()
        foe.despawn()
    }
}
",
    ) else {
        return;
    };
    let sema: Vec<_> = o
        .errors()
        .into_iter()
        .filter(|e| e.file.ends_with(".pta"))
        .collect();
    assert!(sema.is_empty(), "{sema:#?}");
}

/// The example's folder as the ladder builds it: its scripts beside the base
/// library's stand-ins (`tests/mods/patina-towers`), with one of the scripts
/// replaced when a mistake is the one being read.
fn example(mistake: Option<&str>) -> Option<Out> {
    let folder = "examples/scripts/04-tower-defense";
    let mut files: Vec<(String, String)> = Vec::new();
    for name in ["tower", "enemy", "waves"] {
        files.push((
            format!("scripts/{name}.pta"),
            read(&format!("{folder}/{name}.pta")),
        ));
    }
    for name in ["health", "button", "coin_purse"] {
        files.push((
            format!("scripts/base__{name}.pta"),
            read(&format!("tests/mods/patina-towers/scripts/{name}.pta")),
        ));
    }
    if let Some(m) = mistake {
        // t1 to t3 are the tower with one line wrong, t4 the waves.
        let of = if m == "t4" { "waves" } else { "tower" };
        let text = read(&format!("{folder}/mistakes/{m}.pta"));
        files.retain(|(path, _)| *path != format!("scripts/{of}.pta"));
        files.push((format!("scripts/{m}.pta"), text));
    }
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    build(&borrowed)
}

/// The three scripts check, as written.
#[test]
fn the_example_checks() {
    let Some(o) = example(None) else {
        return;
    };
    let wrong: Vec<_> = o
        .errors()
        .into_iter()
        .filter(|e| e.file.ends_with(".pta"))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each mistake's first error is the one its `.expect.json` says: the line, the
/// token and the message, word for word. Help and fix are compared too, and where
/// they differ the difference is the one written here.
#[test]
fn the_examples_mistakes_are_caught() {
    for (m, help, fix) in [
        (
            "t1",
            // The example says "between shots"; the compiler does not know what a
            // timer's runs are.
            Some(
                "The time between runs is one over the rate: `every 1 / fire_rate`. With 2/s, that's every 0.5s.",
            ),
            None,
        ),
        ("t2", None, None),
        ("t3", None, None),
        (
            "t4",
            // The example promises a recheck only when something changes, which this
            // compiler does not do yet, and turns `lives > 0` into `lives == 0`; the
            // compiler writes what is true of the condition: `lives <= 0`.
            Some(
                "Use `wait until world.count(Enemy) == 0 || lives <= 0`. It pauses until then, and the rest of the world carries on meanwhile.",
            ),
            None,
        ),
    ] {
        let Some(o) = example(Some(m)) else {
            return;
        };
        let want: serde_json::Value = serde_json::from_str(&read(&format!(
            "examples/scripts/04-tower-defense/mistakes/{m}.expect.json"
        )))
        .unwrap();
        let errors = o.errors();
        let first = errors
            .iter()
            .filter(|e| e.file == format!("scripts/{m}.pta"))
            .min_by_key(|e| e.line)
            .unwrap_or_else(|| panic!("{m}: no error: {errors:#?}"));
        assert_eq!(
            u64::from(first.line),
            want["line"].as_u64().unwrap(),
            "{m}: {first:#?}"
        );
        assert_eq!(first.token, want["token"].as_str().unwrap(), "{m}");
        assert_eq!(first.message, want["message"].as_str().unwrap(), "{m}");
        assert_eq!(
            first.help,
            help.unwrap_or_else(|| want["help"].as_str().unwrap()),
            "{m}"
        );
        assert_eq!(
            first.fix,
            fix.unwrap_or_else(|| want["fix"].as_str().unwrap()),
            "{m}"
        );
        // And nothing else is wrong with the file.
        let others: Vec<_> = errors
            .iter()
            .filter(|e| e.file.ends_with(".pta") && *e != first)
            .collect();
        assert!(others.is_empty(), "{m}: {others:#?}");
    }
}
