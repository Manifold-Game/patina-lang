//! Review findings about starting values and defaults, end to end: negative starts
//! and a struct's field defaults (S4 = IR-F10d). Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::probe;

#[test]
fn s4_a_var_that_starts_negative_exists_and_is_used() {
    // `var temp = -0.5` was dropped without a word, so each use was "nothing called
    // `temp`".
    let Some(o) = probe(
        "component N08 {
    var temp = -0.5
    var cold: time = -5s
    fn a() {
        temp += 1.0
        cold += 1s
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn s4_field_defaults_of_the_wrong_type_are_errors_at_the_struct() {
    let Some(o) = probe(
        "struct P {
    x: int = \"hello\"
    t: time = 5
    b: bool = 3
}
component B4 {
    var n = 0
    on use(user: Player) {
        let p = P()
        n = p.x + 1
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
    assert_eq!(
        got,
        [
            ("P0301", 2, "\"hello\""),
            ("P0301", 3, "5"),
            ("P0301", 4, "3")
        ],
        "{e:#?}"
    );
}

#[test]
fn s4_a_negative_field_default_is_the_default() {
    let Some(o) = probe(
        "struct Neg {
    x: int = -1
}
component M07 {
    var n = 0
    on use(user: Player) {
        n = Neg().x
    }
}
",
    ) else {
        return;
    };
    let pir = o.clean().pir("M07.use");
    assert!(pir.contains("-1i64"), "{pir}");
}

#[test]
fn s4_a_default_for_a_field_that_may_be_missing_is_there() {
    // `m: int? = 5` and `a: bool? = true` were put in the slot that says whether the
    // value is there: an internal error, or a wrong value read from the next field.
    let Some(o) = probe(
        "struct Maybe {
    m: int? = 5
    b: int = 7
}
struct Flags {
    a: bool? = true
    b: bool = true
}
component T23 {
    var n = 0
    fn later() -> int {
        let s = Maybe()
        return s.b + (s.m ?? 0)
    }
    fn flag() -> bool {
        let f = Flags()
        return f.b
    }
    on use(user: Player) {
        n = later()
        if flag() { n = Maybe().b }
    }
}
",
    ) else {
        return;
    };
    let pir = o.clean().pir("T23.later");
    // `Maybe()` is three values: there, 5, 7.
    assert!(
        pir.contains("1i32") && pir.contains("5i64") && pir.contains("7i64"),
        "{pir}"
    );
    let pir = o.pir("T23.flag");
    // `Flags()` is three values: there, true, true.
    assert_eq!(pir.matches("= 1i32").count(), 3, "{pir}");
}
