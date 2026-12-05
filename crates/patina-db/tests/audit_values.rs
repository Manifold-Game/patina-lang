//! Values the independent audit (2026-12-05) found mis-said: a syntax error in a
//! value is said once, and a number glued to a word that is no unit is P0902
//! (finding 12); a constant at the top of a file that is worked out is P0419, not a
//! setting's P0409 (finding 13); a member written through `self` is P0204 and a type
//! of a mod that is no dependency P0608 (finding 20). Without an engine each test
//! passes without building.

mod review_sema_support;
use review_sema_support::{Out, build};

fn said(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

fn one(src: &str) -> Option<(&'static str, u32, String)> {
    let o = build(&[("scripts/main.pta", src)])?;
    let got = said(&o);
    assert_eq!(got.len(), 1, "{src}: {got:#?}");
    got.into_iter().next()
}

#[test]
fn a_syntax_error_in_a_value_is_said_once() {
    for (src, code, line, token) in [
        (
            "component Big {\n    var big = 0xFF\n}\n",
            "P0101",
            2,
            "0xFF",
        ),
        ("component Big {\n    var big = 1e5\n}\n", "P0101", 2, "1e5"),
        ("component Bank {\n    var f = 5.\n}\n", "P0101", 3, "}"),
        ("component Cafe {\n    var café = 1\n}\n", "P0101", 2, "é"),
        (
            "component Trap {\n    var time_left = 30x\n}\n",
            "P0902",
            2,
            "30x",
        ),
        ("component Shop {\n    let fee = 5%\n}\n", "P0902", 2, "%"),
    ] {
        let Some(got) = one(src) else { return };
        assert_eq!(got, (code, line, token.to_string()), "{src}");
    }
}

#[test]
fn a_known_unit_and_a_remainder_still_read() {
    let Some(o) = build(&[(
        "scripts/main.pta",
        "component Trap {
    var time_left = 30s
    var spare = 0

    on use(by: Player) {
        spare = 7 % 3
        spare = 7 %
            3
    }
}
",
    )]) else {
        return;
    };
    o.clean();
}

#[test]
fn a_constant_at_the_top_that_is_worked_out_is_p0419() {
    for (src, token) in [
        ("let big = 2 + 3\n", "2"),
        ("let here = entity.position\n", "entity"),
    ] {
        let Some(got) = one(src) else { return };
        assert_eq!(got.0, "P0419", "{src}");
        assert_eq!(got.1, 1, "{src}");
        assert!(token.starts_with(&got.2[..1]), "{src}: {got:?}");
    }
}

#[test]
fn a_member_changed_through_self_is_p0204() {
    let Some(got) = one("component Door {
    var times = 0
    on use(by: Player) {
        self.times += 1
    }
}
")
    else {
        return;
    };
    assert_eq!(got, ("P0204", 4, "self".to_string()));
}

#[test]
fn a_type_of_a_mod_that_is_no_dependency_is_p0608_in_code_too() {
    let Some(got) = one("component Gauge {
    on use(by: Player) {
        let e = pumps.Element.frost
    }
}
")
    else {
        return;
    };
    assert_eq!(got, ("P0608", 3, "pumps".to_string()));
}
