//! Review finding S7: "this call's failure is handled" and "this call is started" are
//! said of one call, not of everything written inside it. Each case is a reviewer's
//! probe; each used to end as an internal error at link.

mod review_sema_support;
use review_sema_support::probe;

#[test]
fn s7_a_failing_call_in_an_argument_of_a_handled_call_is_not_handled() {
    let Some(o) = probe(
        "component B6 {
    needs lib: Lib
    on use(user: Player) {
        let e = user.entity_within(lib.reach()) ?? return
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0703", 4, "lib.reach()")
    );
}

#[test]
fn s7_a_failing_call_inside_a_matched_value_is_not_handled() {
    let Some(o) = probe(
        "component B6b {
    needs lib: Lib
    var n = 0
    on use(user: Player) {
        match (if lib.risky(1) > 0 { Phase.waiting } else { Phase.done }) {
            else => { n = 1 }
        }
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0703", 5, "lib.risky(1)")
    );
}

#[test]
fn s7_a_waiting_call_in_an_argument_of_a_started_call_is_not_started() {
    let Some(o) = probe(
        "component B7 {
    needs lib: Lib
    var task: Task? = none
    fn run(n: int) {
        wait 1s
    }
    on use(user: Player) {
        task = start run(lib.slow_n(3))
    }
}
",
    ) else {
        return;
    };
    // The wait is the argument's, in a handler: an error there (and the database
    // adds that it stands in the middle of an expression).
    let errors = o.errors();
    let e = &errors[0];
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0806", 8, "lib.slow_n(3)")
    );
    assert!(
        errors.iter().all(|e| e.token == "lib.slow_n(3)"),
        "{errors:#?}"
    );
}

#[test]
fn s7_the_call_itself_is_still_handled_or_started() {
    let Some(o) = probe(
        "component B8 {
    needs lib: Lib
    var n = 0
    var task: Task? = none
    fn run(count: int) {
        wait 1s
    }
    fn careful() -> int fails Oops {
        let a = try (lib.risky(1))
        let b = lib.risky(a) ?? 0
        return match lib.risky(b) {
            v: int => v
            else => 0
        }
    }
    on use(user: Player) {
        n = careful() ?? 0
        task = start run(n)
        let far = lib.reach() ?? 5m
        let e = user.entity_within(far) ?? return
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    o.clean();
}
