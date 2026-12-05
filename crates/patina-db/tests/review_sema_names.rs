//! Review finding S11 (and SY12's checker half): the rules for names. Types are
//! Capitalized and values lowercase wherever a name is declared (C8); a type's name is
//! its own; `extend` may be written more than once. Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::{Out, build, probe};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn s11_types_are_capitalized_and_values_lowercase_wherever_declared() {
    // Only a component's name, vars, settings and functions were checked.
    let Some(o) = probe(
        "struct lower {
    X: int
}
enum phase2 { Big, small }
enum Shape { Round(Radius: int), flat }
trait walker {
    fn Go(Far: int) -> int
}
pub amount gems
component G8 {
    needs Thing: Lib
    event Fired
    var n = 0
    fn f(X: int) {
        let Y = X
        n = Y
        emit Fired
    }
    on use(Who: Player) {
        for I in [1, 2] { n += I }
        let o: int? = 3
        if let Found = o { n = Found }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0401", 1, "lower".to_string()),
            ("P0405", 2, "X".to_string()),
            ("P0401", 4, "phase2".to_string()),
            ("P0405", 4, "Big".to_string()),
            ("P0405", 5, "Round".to_string()),
            ("P0405", 5, "Radius".to_string()),
            ("P0401", 6, "walker".to_string()),
            ("P0405", 7, "Go".to_string()),
            ("P0405", 7, "Far".to_string()),
            ("P0401", 9, "gems".to_string()),
            ("P0405", 11, "Thing".to_string()),
            ("P0405", 12, "Fired".to_string()),
            ("P0405", 14, "X".to_string()),
            ("P0405", 15, "Y".to_string()),
            ("P0405", 19, "Who".to_string()),
            ("P0405", 20, "I".to_string()),
            ("P0405", 22, "Found".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(e[0].message, "struct names are Capitalized: `lower`");
    assert_eq!(e[0].fix, "rename it `Lower`");
    assert_eq!(
        e[1].message,
        "values and fields start with a small letter: `X`"
    );
}

/// A mod's own type may take the name of one of the engine's types or plain enums
/// [X1, replaced 2026-11-14]: in the mod's code the name is the mod's. The rule it
/// replaces (the name stays the engine's, and the mod's type is an error) meant
/// every name the prelude gains could break a mod that was fine the day before.
#[test]
fn s11_a_mod_s_type_takes_a_name_the_engine_has() {
    let Some(o) = probe(
        "enum Team { green, yellow }
struct Vec3 { n: int }
component C23 {
    var side = Team.green
    var n = 0
    on use(user: Player) {
        let v = Vec3(n: 2)
        n = v.n
        if side == .yellow { n = 0 }
        let spot = entity.position
        n = spot
    }
}
",
    ) else {
        return;
    };
    // The mod's `Team` has the mod's cases and its `Vec3` the mod's field; what the
    // host gives keeps its own type, and a message that must tell them apart says
    // whose it is.
    assert_eq!(seen(&o), [("P0301", 11, "spot".to_string())]);
    assert!(
        o.errors()[0].message.contains("the engine's Vec3"),
        "{}",
        o.errors()[0].message
    );
}

/// What stays reserved: the language's own words, and (in this compiler) the names
/// of the engine's structs and traits. An enum whose cases carry values may take an
/// engine's name (`enum Step`), as a plain enum may.
#[test]
fn s11_the_words_of_the_language_stay_reserved() {
    let Some(o) = probe(
        "enum Entity { a, b }
struct Body { n: int }
enum Step { on, off }
component C24 {
    var n = 0
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0404", 1, "Entity".to_string()),
            ("P0404", 2, "Body".to_string()),
        ]
    );
    assert_eq!(
        o.errors()[0].message,
        "`Entity` is one of the language's own words, so a type can't take its name"
    );
    assert_eq!(
        o.errors()[1].message,
        "`Body` is one of the engine's structs, and a mod's type can't take such a name in this compiler yet"
    );
}

#[test]
fn s11_a_type_a_field_and_a_case_are_each_declared_once() {
    // A second field or case of one name was dropped without a word (the literal
    // then "needed its `x`"), and a second type of one name was never looked at.
    let Some(o) = probe(
        "struct D {
    x: int
    x: float
}
enum E2 { a, a, b }
enum Kind { round(r: int), round(d: int), flat }
enum Twice { one }
struct Twice { n: int }
component Phase {
    var n = 0
    on use(user: Player) {
        let d = D(x: 1)
        n = d.x
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0402", 3, "x".to_string()),
            ("P0402", 5, "a".to_string()),
            ("P0402", 6, "round".to_string()),
            ("P0404", 8, "Twice".to_string()),
            ("P0404", 9, "Phase".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(e[0].message, "`x` already belongs to `D`");
    assert_eq!(e[3].message, "`Twice` is declared twice");
    assert_eq!(
        e[4].message,
        "`Phase` is already a type's name, so a component can't take it"
    );
}

#[test]
fn s11_extend_may_be_written_more_than_once() {
    // A second `extend Motions` was "declared twice", and its functions unknown.
    // How this is lowered and linked, before the optimiser folds and inlines it
    // (`patina_ir::opt`, whose own tests hold the result to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "extend Motions {
    pub fn halt() { stop() }
}
extend Motions {
    pub fn halt2() { halt() }
}
component B9 {
    on use(user: Player) { entity.motion.halt2() }
}
",
        )
    }) else {
        return;
    };
    o.clean();
    assert!(o.pir("Motions.halt2").contains("call Motions.halt"));
}

#[test]
fn s11_extend_may_be_written_in_more_than_one_file() {
    // How this is lowered and linked, before the optimiser folds and inlines it
    // (`patina_ir::opt`, whose own tests hold the result to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        build(&[
            (
                "scripts/a.pta",
                "extend Motions {
    pub fn halt() { stop() }
}
",
            ),
            (
                "scripts/b.pta",
                "extend Motions {
    pub fn halt2() { halt() }
}
component B9 {
    on use(user: Player) { entity.motion.halt2() }
}
",
            ),
        ])
    }) else {
        return;
    };
    o.clean();
    assert!(o.pir("Motions.halt2").contains("call Motions.halt"));
}

#[test]
fn s11_a_mod_may_extend_its_own_struct() {
    // How this is lowered and linked, before the optimiser folds and inlines it
    // (`patina_ir::opt`, whose own tests hold the result to the same values).
    let Some(o) = patina_ir::opt::without(|| {
        probe(
            "struct Q11 {
    x: int
    fn a() -> int { return x }
}
extend Q11 {
    fn b() -> int { return self.x + x + a() }
}
component M11 {
    var n = 0
    on use(user: Player) { n = Q11(x: 1).b() + Q11(x: 2).a() }
}
",
        )
    }) else {
        return;
    };
    o.clean();
    assert!(o.pir("Q11.b").contains("call Q11.a"));
}

#[test]
fn s11_a_type_s_functions_have_one_name_each_wherever_they_are_added() {
    let Some(o) = build(&[
        (
            "scripts/a.pta",
            "struct Q {
    x: int
    fn a() -> int { return x }
}
extend Q {
    fn a() -> int { return 1 }
}
extend Motions {
    pub fn halt() { stop() }
    pub fn halt() { stop() }
}
component A { var n = 0 }
",
        ),
        (
            "scripts/b.pta",
            "extend Motions {
    pub fn halt() { stop() }
}
",
        ),
    ]) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.file.as_str(), e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("scripts/a.pta", "P0402", 6, "a"),
            ("scripts/a.pta", "P0402", 10, "halt"),
            ("scripts/b.pta", "P0402", 2, "halt")
        ],
        "{e:#?}"
    );
}

/// D61: a keyword as a type's name was said twice at one token: the syntax error,
/// and that a component's name is Capitalized.
#[test]
fn d61_a_keyword_as_a_name_is_said_once() {
    let Some(o) = probe("component match {\n    var n = 0\n}\n") else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(got, [("P0101", 1, "match")], "{e:#?}");
}

/// D62: a parameter labelled by a keyword (`for: time`) built, and its body could
/// never read it. It takes a name of its own; without one it is P0225.
#[test]
fn d62_a_keyword_label_gives_its_body_a_name() {
    let Some(o) = probe(
        "component Hold {
    var held = 0s
    fn hold(for length: time) {
        held = length
    }
    fn stay(for: time) {
        held = 1s
    }
    on use(user: Player) {
        hold(for: 2s)
        stay(for: 3s)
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
    assert_eq!(got, [("P0225", 6, "for")], "{e:#?}");
    assert_eq!(
        e[0].message,
        "the body can't read `for`: give it a name, `for length: time`"
    );
}
