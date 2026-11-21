//! Review 2026-11-11, SY5 and SY8 (call L), the checker's half: text is read once,
//! by the lexer. The checker had its own walk of a text literal, with its own
//! escapes and its own idea of where a `{…}` ends (the first `}`).

mod review_sema_support;

use review_sema_support::{alone, probe};

#[test]
fn sy5_an_escape_in_checked_text_is_the_lexer_s() {
    // `\u{41}` was the letter `u` and the number 41.
    let Some(o) = probe(
        "component T5 {
    var n = 0
    on use(user: Player) {
        user.tell(\"\\u{41}{n}\\{x\\}\")
        user.tell(\"\\u{42}\\{y\\}\")
    }
}
",
    ) else {
        return;
    };
    // The text's words, as the mod's catalog holds them: `A`, then the int, then
    // `{x}`, a brace written as a string; and `B{y}` whole (C11; screens-text-1).
    let linked = o.clean().build.linked.as_ref().expect("it links");
    let catalog = linked
        .data_files
        .iter()
        .find(|(p, _)| p == "locales/en/patina-text.ftl")
        .map(|(_, t)| t.as_str())
        .unwrap_or_default();
    assert!(catalog.contains(" = A{ $n }{\"{\"}x{\"}\"}\n"), "{catalog}");
    assert!(catalog.contains(" = B{\"{\"}y{\"}\"}\n"), "{catalog}");
}

#[test]
fn sy8_an_interpolation_ends_where_the_lexer_says() {
    // Each was cut at its first `}`: "expected `}`, found `}`", "this text never
    // ends".
    let Some(o) = probe(
        "component T8 {
    var n = 0
    fn pick(s: text) -> int { return n }
    on use(user: Player) {
        user.tell(\"{if n > 0 { 1 } else { 2 }} left\")
        user.tell(\"{pick(\"}\")}\")
        user.tell(\"{pick(\"{n} of {pick(\"x\")}\")}\")
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn sy8_a_mistake_inside_an_interpolation_is_where_it_is_written() {
    let Some(o) = probe(
        "component T8b {
    var n = 0
    on use(user: Player) {
        user.tell(\"a{}b\")
        user.tell(\"a{n +}b\")
        user.tell(\"a{nope}b\")
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    // The first two are at the `}` that closes the piece: an empty range there.
    assert_eq!(
        got,
        [("P0101", 4, ""), ("P0101", 5, ""), ("P0203", 6, "nope")],
        "{e:#?}"
    );
    assert_eq!(e[0].message, "expected an expression, found `}`");
}

/// SY6. The owner kept the rule that a line starting with `.` continues the line
/// above. So an `if` value's branch that ends in a bare `.case` after a statement
/// reads as a field of that statement's value: the error says so, and its fix
/// writes the line that starts anew.
#[test]
fn sy6_a_case_on_a_line_of_its_own_says_it_was_read_with_the_line_above() {
    let src = "enum Phase { waiting, playing }
component Counter {
    sync var clicks = 0
    sync var phase = Phase.waiting

    on use(by: Player) {
        phase = if clicks > 3 {
            clicks = 0
            .playing
        } else {
            .waiting
        }
    }
}
";
    let Some(o) = alone(src) else {
        return;
    };
    // It was "an int has no field `playing`" and "this branch gives no value".
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0205", 9, ".playing"));
    assert_eq!(
        e.message,
        "`.playing` starts its line, so it goes on from the line above and is read as a field of that line's value"
    );
    assert_eq!(e.fix, "Write Phase.playing");
    let fixed = o.fixed();
    assert_eq!(fixed, src.replace("    .playing", "    Phase.playing"));
    let Some(o) = alone(&fixed) else {
        return;
    };
    o.clean();
}

#[test]
fn sy6_other_lines_that_start_with_a_dot_are_as_they_were() {
    let Some(o) = probe(
        "component Dots {
    var n = 0
    on use(user: Player) {
        entity.motion
            .stop()
        n = 1
            .nope
        n = n
            .waiting()
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.message.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("P0205", 7, "an int has no field `nope`"),
            ("P0206", 9, "an int has no function `waiting`")
        ],
        "{e:#?}"
    );
}

/// D61: a starting value's `{…}` was kept as written, braces and all, and nothing
/// said so.
#[test]
fn d61_a_starting_value_is_fixed_text() {
    let Some(o) = probe(
        "component T61 {
    var n = 1
    var greeting = \"hi {n}\"
    var plain = \"hi \\{n}\"
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(got, [("P0479", 3, "{n}")], "{e:#?}");
    assert_eq!(
        e[0].message,
        "a value written here is fixed text: `{n}` isn't filled in"
    );
}
