//! Rung 9 (the tower defense): `examples/scripts/04-tower-defense`, and each rule it
//! brought, as the checker gives it.
//!
//! - Rates (`2/s`) and what they do with times [T5].
//! - `on every`: a timer, how often it runs (`t1`), and what its code may not do.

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
