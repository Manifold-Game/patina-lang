//! Rung 13: what the checker says about the questbook's new forms, against
//! Manifold's real host bundle. Stage 1: `where` on a match arm.

mod review_sema_support;
use review_sema_support::probe;

const SEEN: &str = "enum Seen { picked(kind: int, amount: int), killed(victim: int), other }
";

#[test]
fn a_guarded_arm_does_not_cover_its_case() {
    let Some(o) = probe(&format!(
        "{SEEN}component G1 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(k, a) where k == 3 => {{ got = a }}
            .killed(_) => {{ got = 1 }}
            .other => {{ got = 2 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0712", 5));
    assert_eq!(e.message, "this match doesn't cover `.picked`");
    assert_eq!(
        e.help,
        "`.picked`'s arm has a `where`, so it may not be taken: add an arm for the rest of `.picked`, or `else`"
    );
}

#[test]
fn a_guarded_arm_then_a_plain_one_covers_it() {
    let Some(o) = probe(&format!(
        "{SEEN}component G2 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(k, a) where k == 3 => {{ got = a }}
            .picked(_, _) => {{ got = 0 }}
            .killed(_) => {{ got = 1 }}
            .other => {{ got = 2 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:?}", o.errors());
}

#[test]
fn a_where_goes_on_an_arm_that_names_a_case() {
    let Some(o) = probe(&format!(
        "{SEEN}component G3 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(_, a) => {{ got = a }}
            else where got > 1 => {{ got = 0 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0717", 7, "where"));
    assert_eq!(
        e.message,
        "a `where` goes on an arm that names a case of an enum"
    );
}

#[test]
fn a_where_is_a_condition() {
    let Some(o) = probe(&format!(
        "{SEEN}component G4 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(k, _) where k => {{ got = 1 }}
            else => {{ got = 0 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.line, e.token.as_str()), (6, "k"));
}
