//! The likeliest mistakes of someone new to programming, each answered with its fix in
//! the reader's own code: one error where there was a pile of them, and help where
//! there was none (the beginners' track, `docs/learn/`).

use patina_sema::{Diagnostic, Severity};

/// Everything the build of one script says, errors and warnings, in order.
fn said(script: &str) -> Vec<Diagnostic> {
    match patina_toy::build::build("game", &[("scripts/a.pta".into(), script.into())]) {
        Ok(b) => b.warnings,
        Err(ds) => ds,
    }
}

/// One line of a diagnostic: its code, message, help and each fix's edit.
fn line(d: &Diagnostic, script: &str) -> String {
    let mut out = format!("{} {}", d.code, d.message);
    if let Some(h) = &d.help {
        out.push_str(&format!(" | help: {h}"));
    }
    for f in &d.fixes {
        for e in &f.edits {
            let was = &script[e.range.start as usize..e.range.end as usize];
            out.push_str(&format!(" | fix: `{was}` -> `{}`", e.insert));
        }
    }
    out
}

/// What the build of `script` says, a line each.
fn lines(script: &str) -> Vec<String> {
    said(script).iter().map(|d| line(d, script)).collect()
}

fn actor(body: &str) -> String {
    format!("actor A {{\n{body}\n}}\n")
}

#[test]
fn an_equals_sign_in_a_condition_is_the_comparison_it_meant() {
    let script = actor(
        "    var keys = 0\n    on tick {\n        keys += 1\n        if keys = 3 {\n            print(\"three\")\n        }\n    }",
    );
    assert_eq!(
        lines(&script),
        [
            "P0101 `=` puts a value in a var: to compare two values, write `==` | help: did you mean `keys == 3`? | fix: `=` -> `==`"
        ]
    );
    let script = actor(
        "    var fuel = 3\n    fn burn() {\n        while fuel = 0 {\n            wait 1s\n        }\n    }",
    );
    assert_eq!(
        lines(&script),
        [
            "P0101 `=` puts a value in a var: to compare two values, write `==` | help: did you mean `fuel == 0`? | fix: `=` -> `==`"
        ]
    );
}

#[test]
fn a_function_name_a_letter_off_asks_did_you_mean() {
    let script = actor("    on start {\n        prnt(\"hi\")\n    }");
    assert_eq!(
        lines(&script),
        [
            "P0208 there is no function `prnt` | help: did you mean `print`? | fix: `prnt` -> `print`"
        ]
    );
    // The language's own rounding, and a function at the top of a file.
    let script = format!(
        "fn twice(n: int) -> int => n * 2\n\n{}",
        actor("    on start {\n        print(\"{flor(1.5)} {twise(2)}\")\n    }")
    );
    let said = lines(&script);
    assert!(
        said.iter()
            .any(|l| l.contains("help: did you mean `floor`?")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|l| l.contains("help: did you mean `twice`?")),
        "{said:?}"
    );
}

#[test]
fn a_range_in_words_is_written_with_two_dots() {
    let script = actor(
        "    on start {\n        for n in 1 to 3 {\n            print(\"{n}\")\n        }\n    }",
    );
    assert_eq!(
        lines(&script),
        [
            "P0101 Patina counts with `..`, not `to`: write `1..3` | help: `1..3` counts from 1 up to 3, 3 included; to stop before 3, write `1 until 3` | fix: ` to ` -> `..`"
        ]
    );
}

#[test]
fn a_loop_over_a_number_counts_up_to_it_in_words_a_beginner_knows() {
    let script =
        actor("    on start {\n        for n in 3 {\n            print(\"{n}\")\n        }\n    }");
    assert_eq!(
        lines(&script),
        [
            "P0906 `for` goes over a list or a range, and `3` is one number | help: to count from 1 up to 3, 3 included, write `for n in 1..3` | fix: `3` -> `1..3`"
        ]
    );
    let script =
        actor("    on start {\n        for n in \"abc\" {\n            print(n)\n        }\n    }");
    let said = lines(&script);
    assert!(
        said[0].starts_with("P0906 `for` goes over a list or a range, and this is a string"),
        "{said:?}"
    );
    assert!(!said[0].contains("query"), "{said:?}");
}

#[test]
fn a_quote_inside_a_string_says_it_ended_the_string() {
    let script = actor("    on start {\n        print(\"She says \"hi\"\")\n    }");
    assert_eq!(
        lines(&script),
        [
            "P0101 this `\"` ends the string, so `hi` is outside it | help: to put a `\"` inside a string, write `\\\"`: `\"She says \\\"hi\\\"\"` | fix: `\"She says \"hi\"\"` -> `\"She says \\\"hi\\\"\"`"
        ]
    );
}

#[test]
fn adding_to_a_string_points_to_a_slot() {
    let script =
        actor("    var name = \"Ada\"\n    on start {\n        print(\"Hello, \" + name)\n    }");
    assert_eq!(
        lines(&script),
        [
            "P0311 `+` doesn't work on a string and a string | help: `+` adds numbers; to put words and values together, write one string with a slot: `\"Hello, {name}\"` | fix: `\"Hello, \" + name` -> `\"Hello, {name}\"`"
        ]
    );
    let script =
        actor("    var score = 3\n    on start {\n        print(\"Score: \" + score)\n    }");
    let said = lines(&script);
    assert!(said[0].contains("`\"Score: {score}\"`"), "{said:?}");
}

#[test]
fn a_maybe_in_a_sum_or_a_comparison_says_what_to_do_when_it_is_none() {
    let script = actor(
        "    var best: int? = none\n    on start {\n        if best == 3 {\n            print(\"three\")\n        }\n        let next = best + 1\n    }",
    );
    assert_eq!(
        lines(&script),
        [
            "P0903 `==` doesn't compare values of type `int?` | help: `best` may be none: say what to use then, as in `(best ?? 0) == 3`, or check first with `if let b = best { … }`, then use `b` | fix: `best` -> `(best ?? 0)`",
            "P0311 `+` doesn't work on an int? and an int | help: `best` may be none: say what to use then, as in `(best ?? 0) + 1`, or check first with `if let b = best { … }`, then use `b` | fix: `best` -> `(best ?? 0)`",
        ]
    );
}

#[test]
fn a_string_is_called_a_string_and_print_takes_one() {
    let script = actor("    on start {\n        print(\"never\n    }");
    assert_eq!(
        lines(&script),
        ["P0101 this string never ends: add the closing `\"`"]
    );
    let script = actor("    var visitors = 3\n    on start {\n        print(visitors)\n    }");
    assert_eq!(
        lines(&script),
        [
            "P0301 what `print` writes must be a string, but this is an int | help: put it in a string's slot: `print(\"{visitors}\")` | fix: `visitors` -> `\"{visitors}\"`"
        ]
    );
}

#[test]
fn a_declaration_that_failed_to_parse_says_nothing_more_at_its_uses() {
    // A unit apart from its number: the setting is of no type, so `floor` says
    // nothing of the rate the `8` would have made.
    let script = actor(
        "    let open_for = 8 min\n    let bake_time = 90s\n    on start {\n        print(\"{open_for}\")\n        let loaves = floor(open_for / bake_time)\n        let x = 3 min\n        let y = floor(x / bake_time)\n    }",
    );
    assert_eq!(
        lines(&script),
        [
            "P0101 `min` is a unit, and a unit touches its number | help: write `8min`, without a space | fix: `8 min` -> `8min`",
            "P0101 `min` is a unit, and a unit touches its number | help: write `3min`, without a space | fix: `3 min` -> `3min`",
        ]
    );
    // A name with a space: its uses, under the name it meant, say nothing.
    let script = actor(
        "    let pocket money = 5\n    var coins = 0\n    on tick {\n        coins += pocket_money\n        print(\"Saved {pocket_money}.\")\n        let spare change = 2\n        coins += spare_change\n    }",
    );
    assert_eq!(
        lines(&script),
        [
            "P0101 a name can't have a space in it | help: join the words with `_`: `pocket_money` | fix: `pocket money` -> `pocket_money`",
            "P0101 a name can't have a space in it | help: join the words with `_`: `spare_change` | fix: `spare change` -> `spare_change`",
        ]
    );
    // A typo in the name: the same.
    let script = actor(
        "    var gold-count = 3\n    on start {\n        gold_count += 1\n        print(\"{gold}\")\n    }",
    );
    let said = lines(&script);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("P0101 "), "{said:?}");
}

/// The warnings P0825 gives for `script`, which must build.
fn endless(script: &str) -> Vec<String> {
    let b = patina_toy::build::build("game", &[("scripts/a.pta".into(), script.into())])
        .unwrap_or_else(|ds| panic!("{ds:?}"));
    b.warnings
        .iter()
        .filter(|d| d.code == "P0825")
        .inspect(|d| assert_eq!(d.severity, Severity::Warning))
        .map(|d| line(d, script))
        .collect()
}

#[test]
fn a_loop_that_waits_but_changes_nothing_its_condition_reads_is_warned_about() {
    let script = actor(
        "    var fuel = 3\n    on start {\n        while fuel > 0 {\n            print(\"burning\")\n            wait 1s\n        }\n    }",
    );
    assert_eq!(
        endless(&script),
        [
            "P0825 nothing changes `fuel`, so this loop never ends | help: change `fuel` inside the loop, as in `fuel -= 1`, so that the loop can end; to repeat for as long as the game runs, write `while true`"
        ]
    );
    // A local, which only the loop could change.
    let script = actor(
        "    fn count() {\n        var n = 3\n        while n > 0 {\n            wait 1s\n        }\n    }",
    );
    assert_eq!(endless(&script).len(), 1);
}

#[test]
fn a_loop_whose_condition_may_change_from_outside_is_not_warned_about() {
    for (what, body) in [
        // Another handler changes it while the loop waits.
        (
            "another handler",
            "    var fuel = 3\n    on start {\n        while fuel > 0 {\n            wait 1s\n        }\n    }\n    on tick {\n        fuel -= 1\n    }",
        ),
        // A function another unit may call changes it.
        (
            "a function",
            "    var fuel = 3\n    on start {\n        while fuel > 0 {\n            wait 1s\n        }\n    }\n    fn refuel() {\n        fuel = 0\n    }",
        ),
        // The host keeps it.
        (
            "a saved var",
            "    saved var fuel = 3\n    on start {\n        while fuel > 0 {\n            wait 1s\n        }\n    }",
        ),
        // The host's clock moves on.
        (
            "a host read",
            "    on start {\n        while clock.now() < 5 {\n            wait 1s\n        }\n    }",
        ),
        // On purpose.
        (
            "while true",
            "    on start {\n        while true {\n            print(\"beat\")\n            wait 1s\n        }\n    }",
        ),
        // It leaves another way.
        (
            "a break",
            "    var fuel = 3\n    on start {\n        while fuel > 0 {\n            wait 1s\n            if clock.now() > 5 {\n                break\n            }\n        }\n    }",
        ),
        // The loop changes it.
        (
            "the loop",
            "    var fuel = 3\n    on start {\n        while fuel > 0 {\n            fuel -= 1\n            wait 1s\n        }\n    }",
        ),
    ] {
        assert_eq!(endless(&actor(body)), Vec::<String>::new(), "{what}");
    }
}

#[test]
fn a_loop_that_never_waits_offers_both_fixes() {
    let script = actor(
        "    var fuel = 3\n    on start {\n        while fuel > 0 {\n            print(\"burning\")\n        }\n    }",
    );
    let said = lines(&script);
    assert_eq!(
        said[0],
        "P0821 This loop never waits, so it would run forever in one tick. | help: If the loop should change `fuel`, change it inside the loop, as in `fuel -= 1`. If it waits for something else to change it, use `wait until fuel <= 0`: it pauses until then, and the rest of the world carries on meanwhile."
    );
}
