//! B8: a float never quietly becomes an int. Where an int is wanted of one, P0301
//! offers `div`, `round`, `floor` or `ceil`, and its fix rounds the value. A value
//! of another type is told only that it doesn't fit.

mod review_sema_support;
use review_sema_support::probe;

const TALLY: &str = "component Tally {
    var score = 0
    let multiplier = 1.5

    on use(by: Player) {
        score = score * multiplier
    }
}
";

#[test]
fn a_float_given_to_an_int_is_offered_a_whole_number() {
    let Some(o) = probe(TALLY) else { return };
    let e = o.only();
    assert_eq!(
        (e.code, e.token.as_str(), e.message.as_str()),
        (
            "P0301",
            "score * multiplier",
            "`score` must be an int, but this is a float"
        )
    );
    for word in ["`div`", "`round(x)`", "`floor(x)`", "`ceil(x)`"] {
        assert!(e.help.contains(word), "{word} in {:?}", e.help);
    }
    assert_eq!(e.fix, "Round it to a whole number");
    assert!(
        o.fixed()
            .contains("        score = round(score * multiplier)\n"),
        "{}",
        o.fixed()
    );
}

#[test]
fn a_bool_given_to_an_int_is_offered_nothing() {
    let Some(o) = probe(
        "component Tally {
    var score = 0

    on use(by: Player) {
        score = true
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(e.code, "P0301");
    assert_eq!(e.help, "");
    assert_eq!(e.fix, "");
}
