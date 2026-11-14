//! Rung 9 (the tower defense): `examples/scripts/04-tower-defense`, and each rule it
//! brought, as the checker gives it.
//!
//! - Rates (`2/s`) and what they do with times [T5].
//! - `on every`: a timer, how often it runs (`t1`), and what its code may not do.
//! - Ranges after `for … in` [T4], and a `while` that can never end (`t4`).

mod review_sema_support;
use review_sema_support::{Out, probe, read};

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
    assert_eq!(
        seen(&o)[..3],
        [
            ("P0301", 4, "1s".to_string()),
            ("P0301", 4, "3s".to_string()),
            ("P0915", 5, "..".to_string()),
        ]
    );
    assert_eq!(
        e[0].message,
        "a range's start must be an int, but this is a time"
    );
    // The loop's own name cannot be assigned: it is a `let` of each pass.
    assert_eq!(e[3].line, 6);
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
