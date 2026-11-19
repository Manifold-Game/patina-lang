//! Review findings about values that flow: a `Player` used as an `Entity` (S1), one-line
//! `=>` functions (S5), the arms of a `match` (S3), `T` against `T?` (S8) and a struct
//! literal's order (IR-F12). Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::{Out, probe};

/// A handler `on use(user: Player)` has the component's three values, then the
/// player's five: its peer, its lasting id (two) and its body (`%6`, `%7`). Code that
/// means the player's body copies those two, never the first two.
fn takes_the_body(o: &Out, function: &str) {
    let pir = o.clean().pir(function);
    assert!(
        pir.contains(" = %6\n") && pir.contains(" = %7\n"),
        "the body's handle and id are used:\n{pir}"
    );
    assert!(
        !pir.contains(" = %3\n") && !pir.contains(" = %4\n"),
        "the peer and the id's first half are not taken for an entity:\n{pir}"
    );
}

#[test]
fn s1_a_player_kept_as_an_entity_is_its_body() {
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component K1 {
    on use(user: Player) {
        let e: Entity = user
        e.despawn()
    }
}
",
        )
    }) else {
        return;
    };
    takes_the_body(&o, "K1.use");
}

#[test]
fn s1_a_player_assigned_to_an_entity_is_its_body() {
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component K2 {
    on use(user: Player) {
        var e: Entity = entity
        e = user
        e.despawn()
    }
}
",
        )
    }) else {
        return;
    };
    let pir = o.clean().pir("K2.use");
    assert!(pir.contains(" = %6\n") && pir.contains(" = %7\n"), "{pir}");
    assert!(
        !pir.contains(" = %3\n") && !pir.contains(" = %4\n"),
        "{pir}"
    );
}

#[test]
fn s1_a_player_in_an_if_value_is_its_body() {
    let Some(o) = probe(
        "component K3 {
    var n = 0
    on use(user: Player) {
        let e = if n > 0 { user } else { entity }
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K3.use");
    // The other way round too: the entity first.
    let Some(o) = probe(
        "component K3 {
    var n = 0
    on use(user: Player) {
        let e = if n > 0 { entity } else { user }
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K3.use");
}

#[test]
fn s1_a_player_after_or_else_is_its_body() {
    let Some(o) = probe(
        "component K4 {
    on use(user: Player) {
        let t = user.entity_within(5m) ?? user
        t.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K4.use");
}

#[test]
fn s1_a_player_given_back_as_an_entity_is_its_body() {
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component K5 {
    fn body(p: Player) -> Entity {
        return p
    }
    on use(user: Player) {
        body(user).despawn()
    }
}
",
        )
    }) else {
        return;
    };
    // `body` takes the component's three values and the player's five, and gives the
    // body's two.
    takes_the_body(&o, "K5.body");
    assert!(
        o.pir("K5.body").contains("-> [I64, I64]"),
        "an entity's two"
    );
}

#[test]
fn s1_a_player_in_a_match_arm_is_its_body() {
    // How this is lowered and linked, before the optimiser folds and inlines it
    // (`patina_ir::opt`, whose own tests hold the result to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component K7 {
    needs lib: Lib
    on use(user: Player) {
        let e = match lib.risky(1) {
            v: int => entity
            .bad => user
            .worse => entity
        }
        e.despawn()
    }
}
",
        )
    }) else {
        return;
    };
    takes_the_body(&o, "K7.use");
}

#[test]
fn s1_a_player_where_an_entity_may_be_missing_is_its_body() {
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component K8 {
    on use(user: Player) {
        let e: Entity? = user
        if let found = e { found.despawn() }
    }
}
",
        )
    }) else {
        return;
    };
    takes_the_body(&o, "K8.use");
}

#[test]
fn s5_a_one_line_function_runs_its_value() {
    // How this is lowered and linked, before the optimiser folds and inlines it
    // (`patina_ir::opt`, whose own tests hold the result to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component G1 {
    needs lib: Lib
    fn ping() => lib.bump()
    on use(user: Player) { ping() }
}
",
        )
    }) else {
        return;
    };
    let pir = o.clean().pir("G1.ping");
    assert!(pir.contains("call Lib.bump"), "the call is there:\n{pir}");
}

#[test]
fn s5_a_one_line_function_is_checked() {
    let Some(o) = probe(
        "component E50 {
    needs lib: Lib
    var n = 0
    fn ping() => lib.nonexistent()
    on use(user: Player) { ping() }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0206", 4, "nonexistent")
    );
}

#[test]
fn s5_a_one_line_function_gives_its_value() {
    let Some(o) = probe(
        "struct Q {
    x: int
    fn dbl() -> int => x * 2
}
component C16b {
    var n = 0
    fn one() -> int => 1
    on use(user: Player) { n = one() + Q(x: 2).dbl() }
}
",
    ) else {
        return;
    };
    let pir = o.clean().pir("C16b.one");
    assert!(pir.contains("return"), "{pir}");
    assert!(o.pir("Q.dbl").contains("return"));
}

#[test]
fn s5_a_one_line_function_s_value_must_fit() {
    let Some(o) = probe(
        "component C16c {
    var n = 0
    fn one() -> int => \"one\"
    fn none_given() => 5
    on use(user: Player) { n = one() }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    assert_eq!(e.len(), 2, "{e:#?}");
    assert_eq!(
        (e[0].code, e[0].line, e[0].token.as_str()),
        ("P0301", 3, "\"one\"")
    );
    assert_eq!(
        (e[1].code, e[1].line, e[1].token.as_str()),
        ("P0307", 4, "5")
    );
}

#[test]
fn s5_a_one_line_function_that_waits_is_a_wait() {
    // A handler that calls it runs as a task, as for any function that waits.
    let Some(o) = probe(
        "component G6 {
    needs lib: Lib
    fn slowly() => lib.slow()
    on use(user: Player) { slowly() }
}
",
    ) else {
        return;
    };
    o.clean().pir("G6.use#wait");
}

#[test]
fn s3_the_arms_of_a_match_on_a_failing_call_give_one_type() {
    // The bools were stored into the enum var.
    let Some(o) = probe(
        "component Q1 {
    needs lib: Lib
    var phase = Phase.waiting
    on use(user: Player) {
        phase = match lib.risky(1) {
            v: int => Phase.done
            .bad => true
            .worse => false
        }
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
    assert_eq!(got, [("P0301", 7, "true"), ("P0301", 8, "false")], "{e:#?}");
    assert_eq!(
        e[0].message,
        "each arm's value must be a Phase, but this is a bool"
    );
}

#[test]
fn s3_arms_of_different_types_are_errors_with_no_type_wanted_too() {
    let Some(o) = probe(
        "component B5 {
    needs lib: Lib
    var n = 0
    on use(user: Player) {
        let x = match lib.risky(1) {
            v: int => v
            .bad => \"oops\"
            .worse => true
        }
        n = x + 1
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
        [("P0301", 7, "\"oops\""), ("P0301", 8, "true")],
        "{e:#?}"
    );
}

#[test]
fn s3_arms_join_as_the_branches_of_an_if_do() {
    // A player first and an entity after is an entity, as `if` gives; a value first
    // and one that may be missing after is one that may be missing.
    // How this is lowered and linked, before the optimiser folds and inlines it
    // (`patina_ir::opt`, whose own tests hold the result to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "component K9 {
    needs lib: Lib
    var n = 0
    var phase = Phase.waiting
    on use(user: Player) {
        let e = match lib.risky(1) {
            v: int => user
            .bad => entity
            .worse => user
        }
        e.despawn()
        let maybe: int? = 3
        let m = match phase {
            .waiting => 5
            .playing => maybe
            .done => none
        }
        n = m ?? 0
    }
}
",
        )
    }) else {
        return;
    };
    takes_the_body(&o, "K9.use");
}

#[test]
fn ir_f12_a_struct_literal_s_values_are_worked_out_as_written() {
    // `a` took the first call's result, though `b: bump()` is written first.
    // How this is lowered, before the optimiser folds it (`patina_ir::opt`, whose
    // own tests hold the folded code to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "struct Pair {
    a: int
    b: int
}
component T29 {
    sync var clicks = 0
    fn bump() -> int {
        clicks += 1
        return clicks
    }
    fn make() -> int {
        let p = Pair(b: bump(), a: bump())
        return p.a * 10 + p.b
    }
    on use(user: Player) { clicks = make() }
}
",
        )
    }) else {
        return;
    };
    let pir = o.clean().pir("T29.make");
    // The two calls' results, in the order they are made.
    let results: Vec<&str> = pir
        .lines()
        .filter(|l| l.contains("call T29.bump"))
        .map(|l| l.trim().split(']').next().unwrap().trim_start_matches('['))
        .collect();
    assert_eq!(results.len(), 2, "{pir}");
    // The struct is `a` then `b`: two copies, after the calls.
    let after = pir.split("call T29.bump").nth(2).unwrap();
    let copies: Vec<&str> = after
        .lines()
        .filter_map(|l| l.trim().split_once(" = "))
        .filter(|(_, from)| results.contains(from))
        .map(|(_, from)| from)
        .collect();
    assert_eq!(
        copies,
        [results[1], results[0]],
        "`a` is the second call's and `b` the first's:\n{pir}"
    );
}

#[test]
fn s8_a_value_against_one_that_may_be_missing_is_not_compared() {
    // `m == 5` was refused; `5 == m` compared the 5 with whether `m` is there.
    let Some(o) = probe(
        "component B1 {
    var n = 0
    fn same_int(m: int?) -> bool { return 5 == m }
    fn same_bool(m: bool?) -> bool { return true == m }
    fn same_str(m: string?) -> bool { return \"a\" != m }
    fn same_case(m: Phase?) -> bool { return Phase.done == m }
    fn other_way(m: int?) -> bool { return m == 5 }
    on use(user: Player) { n = 1 }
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
            ("P0903", 3, "=="),
            ("P0903", 4, "=="),
            ("P0903", 5, "!="),
            ("P0903", 6, "=="),
            ("P0903", 7, "==")
        ],
        "{e:#?}"
    );
}

#[test]
fn s8_an_if_value_with_one_branch_that_may_be_missing_wraps_the_other() {
    let Some(o) = probe(
        "component B2 {
    var n = 0
    fn pick(c: bool, m: bool?) -> bool? {
        let r = if c { true } else { m }
        return r
    }
    on use(user: Player) {
        let a: int? = 5
        let x = if n > 0 { 7 } else { a }
        n = x ?? 0
        if pick(true, m: none) ?? false { n = 2 }
    }
}
",
    ) else {
        return;
    };
    // `true` in the first branch is there (1) and true (1): two values set.
    let pir = o.clean().pir("B2.pick");
    assert!(pir.matches("= 1i32").count() >= 2, "{pir}");
}
