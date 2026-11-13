//! Review 2026-11-11, SY5 and SY8 (call L), the checker's half: text is read once,
//! by the lexer. The checker had its own walk of a text literal, with its own
//! escapes and its own idea of where a `{…}` ends (the first `}`).

mod review_sema_support;

use review_sema_support::probe;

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
    // The text's constant pieces, as the program holds them: `A`, then the int,
    // then `{x}`; and `B{y}` whole.
    let linked = o.clean().build.linked.as_ref().expect("it links");
    let data: Vec<String> = linked
        .pir
        .data
        .iter()
        .map(|d| String::from_utf8_lossy(d).into_owned())
        .collect();
    assert_eq!(data[..3], ["A", "{x}", "B{y}"], "{data:?}");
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
